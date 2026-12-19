---
type: epic
title: "Reasoning adapter residuals"
parent: initiative-maos
covers: ["R9"]
sources:
  - _bmad-output/initiative-maos/initiative-maos.md
  - _bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/epic-32-reasoning-intent-and-replay-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-33-provider-dialects/epic-33-provider-dialects-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations-retrospective.md
companions: []
after: []
refined: true
risk: high
status: done
---

# Reasoning adapter residuals

## Description

Close bounded code-level seams left by the four retrospectives without rewriting historical evidence or asserting vendor interoperability from synthetic examples.

## Outcome

Operators retain billable usage on locally rejected replies, readable recordings, explicit effort semantics, owner-aware continuation access and a stronger resolver drift gate.

## Requirements

- R1 (parent R9; 33 F3): Retain validated billable usage when a Kimi reply cannot be accepted, without asserting null content is vendor-supported.
- R2 (parent R9; 32 F5): A nonconforming observation cannot produce an unreadable v2 cassette.
- R3 (parent R9; 32 F6): Every Anthropic effort level is honestly carried only when reviewed evidence permits, or refused/degraded explicitly according to caller policy.
- R4 (parent R9; 31 F4): Complete declared capability tables and admitted grammar boundaries have a deterministic drift gate.
- R5 (parent R9; 34 F7): Event sources make owner authorization explicit; no owner-agnostic fallback silently serves another principal.
- R6 (parent R9; 34.2 limit): Validated Anthropic tool-reply usage survives a malformed billable reply, without publishing artifacts.

## Constraints

No live calls or spend, kernel source changes, new dependencies, features, WIT or CI. Kernel source delta measured at build must be zero; if not possible, stop and state the exact reason. Historical cassettes and Spirit archives stay byte-identical. Comments and diagnostics must not contain ticket references, chronology, credentials, model IDs, untrusted strings or artifact bytes. Every new test has a planted red; every registered filter executes at least one test. Compare full touched-crate suite failures to baseline; known maos-bin baseline reds: `crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`; flaky: `stub_scenes::deadlines_kill_is_bounded_and_verdict_is_shared`, `spawned_lifecycle_20_9`, `external_kms_wiring_23_8`.

## Done when

- All six stories' focused witnesses and affected crate suites have recorded nonzero counts and baseline comparison, with planted reds.
- Historical artifact bytes and default vendor wire bytes are preserved; kernel delta is measured zero.
- The retrospective names any remaining owner, trigger and evidence, without claiming live interoperability.

## Boundaries

- OpenAI default/holdout migration: profile owner and operator, separately filed 31.7; trigger retirement review and named human approval. Measured holdouts and historical replay remain pinned unless a separate paid remeasurement is approved.
- Kimi null content vendor validity: provider owner; trigger reviewed vendor evidence or authorized capture. This epic preserves usage on a locally refused shape only, not an assertion that it is a valid answer.
- OpenAI/Gemini/Kimi system-prompt slots, ID alphabet and signed live round trips: provider owner; trigger reviewed per-wire evidence and authorized capture. Synthetic documented-shape fixtures are not captures.
- Effective-request audit digest, operation label and multi-round semantics: security architect and consumer owner; trigger a separately approved consumer contract. Source-side authorization does not claim to fix audit coverage.
- Hosted image/landing evidence, baseline reds and timing flakes: release and test-infrastructure owners; trigger exact landing/release proof or isolated repair. Human checkpoint exceptions remain scoped to their recorded decisions.
- Steward and cassette module split: respective maintainers; trigger next substantive change with pinned behavior tests. Size alone is not a defect.

## References

- Parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- Retrospectives — the four files in `sources`, Findings, Action items and Rerun.
- Residual precedent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | File six independent failure-domain slices, with separate provider files; shared test files may need coordinated merges. | Each has an observable offline exit; none requires a later story. |
| D2 | Do not file pure steward or cassette module splits. | Their retrospectives identify concentration, not a demonstrated defect; split on substantive maintenance with behavior-pinned tests. |
| D3 | Keep evidence-dependent vendor claims and product/security decisions parked with owners and triggers. | No new evidence, live call or human approval is delegated. |
| D4 | Preserve accounting on refused Kimi null replies, without accepting the shape as a valid answer. | Accounting a malformed billable response is locally decidable without deciding vendor validity. |
| D5 | Preserve current explicit effort degradation and strict refusal unless reviewed facts establish a narrower safe wire behavior. | No unsupported vendor capability is invented. |
| D6 | No separate PRD: scope is retrospective-defined maintenance with no UI or product discovery. | Operator delegated these bounded rulings. |
