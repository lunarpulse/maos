---
type: epic
title: "Vendor captures and system-prompt slot evidence"
parent: initiative-maos
covers: ["R9"]
sources:
  - _bmad-output/initiative-maos/initiative-maos.md
  - _bmad-output/initiative-maos/tickets/epic-33-provider-dialects/epic-33-provider-dialects-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals-retrospective.md
companions: []
after: []
refined: true
risk: high
status: in-progress
---
# Vendor captures and system-prompt slot evidence

## Description
Replace synthetic-only vendor claims with bounded, reviewed live observations and independently establish system-prompt continuation semantics. Documentation and local tests are not live interoperability proof.

## Outcome
An operator can safely record and review actual vendor exchanges, and continuation providers accept a system prompt only on evidence-supported wires and transitions.

## Requirements
- R1 (parent R9; 34 finding 6): An opt-in, spend-bounded, offline-testable capture and verification workflow records sanitized exchanges with provenance and rejects corrupted or unreviewed evidence.
- R2 (parent R9; 34 finding 3): Reviewed vendor documentation establishes or explicitly leaves unknown the system slot and continuation semantics for OpenAI Responses, Gemini and Kimi.
- R3 (parent R9; 34.2 D11): Providers carry system prompts only for documentary-supported slots and transitions; all other cases retain their fail-closed refusal and artifact binding.
- R4 (parent R9; 33 and 34 finding 6): An authorized operator captures OpenAI Responses cutoff and encrypted reasoning tool continuations and reviews receipt, usage and model policies against evidence.
- R5 (parent R9; 33 and 34 finding 6): An authorized operator captures Anthropic `2026-10-21` signed-thinking tool continuation and reviews its round trip.
- R6 (parent R9; 34 finding 6): An authorized operator captures Gemini signed-parts tool continuation and reviews its round trip.
- R7 (parent R9; 33 F3 and 34 finding 6): An authorized operator captures Kimi assistant-message reasoning tool continuation and reviews its round trip and any observed cutoff accounting shape.

## Constraints
No vendor credentials or spend approval are available at filing. Never fabricate a capture; synthetic fixtures remain labeled synthetic until replaced by accepted captures. The live stories require separate operator-provided key-variable names, approved USD caps and exact model IDs; never record credentials. No CI live calls. Kernel delta forecast zero: `xtask/kernel-core-baseline.toml` remains unchanged at 29,349 lines; measure before and after, stop if growth is necessary. No Cargo.toml, WIT or CI edits without a new explicit operator decision row. Preserve receipt validation, budget accounting, continuation isolation, raw signed artifact bytes and existing audit limitations. A digest chain detects changes only relative to a trusted externally retained anchor; it cannot prove a capture is authentic or reject an adept fabrication by itself. Independent named human provenance and privacy review are mandatory before golden promotion.

## Done when
- Stories 36.1–36.3 meet their offline and reviewed-document evidence criteria; supported system-slot behavior passes focused wire/binding tests and unsupported behavior remains refused.
- Each of the four HITL stories is accepted with reviewed actual request/response pairs and successful vendor continuation where applicable; all named synthetic golden cases are replaced by accepted real captures or a specifically identified unobserved case remains a blocker. Merely creating the harness, accepting synthetic fixtures, or getting a partial vendor reply does not satisfy this gate.
- Each disputed guarantee is classified as documented, observed only for a named run, contradicted, or still unknown; no sample becomes a universal vendor guarantee. Policy changes require evidence and explicit operator acceptance where accounting or identity protection changes.
- Verify focused tests with nonzero counts, privacy/provenance reviews, exact kernel measurement and baseline equality; retain original known test failures as known, not newly attributed. Retrospective records residual limitations.

## Boundaries
No multi-round feature, new consumer, effective-request journal repair, authorization redesign, general baseline-flake repair, paid evaluation or release authorization. Existing 34.1/34.2 audit limitations and 35 accounting decisions remain in force. Captures do not establish all model/version behavior or prove signing-key, account, or principal binding.

## References
- Parent and retrospectives — files in `sources`.
- Prior vendor evidence — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/` and `_bmad-output/initiative-maos/tickets/epic-34-continuations/evidence/`.
- D11 — `_bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts.md`.
- Kernel baseline — `xtask/kernel-core-baseline.toml`.

## Notes
| Decision | Ruling | Reason |
|---|---|---|
| D1 (2026-12-19) | Three AFK stories followed by one HITL capture story per vendor. | Documentation and implementation do not require credentials; provider runs have independent approvals and failure domains. |
| D2 (2026-12-19) | Serialize capture stories 36.4 → 36.5 → 36.6 → 36.7; each needs 36.1 directly or transitively. | They promote shared fixture inventory and verifier contracts; avoid conflicting edits. |
| D3 (2026-12-19) | Require explicit cap and key variable each run; no default spend or implicit env discovery. | No spend has been authorized. Cap enforcement must conservatively bound all attempts before dispatch, not merely report cost afterward. |
| D4 (2026-12-19) | Use an operator-held trust anchor plus independent human review; digest chain is tamper evidence, not proof of origin. | Headers, timestamps and hashes are forgeable by the recorder. |
| D5 (2026-12-19) | Document first, implement only evidence-supported transitions; unchanged prompt binding stays enforced when change semantics are unknown. | Slot location alone does not prove changed signed-context validity. |
| D6 (2026-12-19) | Keep risky receipt and accounting protections until documentary proof or reviewed capture plus a separately recorded operator decision justifies a precise alternative. | Finite observations cannot establish a universal guarantee. |
| D7 (2026-12-19) | No extra PRD; this is the operator-specified bounded provider-evidence scope, no UI discovery. | Existing retrospectives and request settle the intended outcome; implementation is evidence-gated. |
| D8 (2026-12-19) | No dependency, WIT or CI changes are pre-authorized; request a new operator decision if unavoidable. | The zero-kernel and offline boundaries take precedence. |
