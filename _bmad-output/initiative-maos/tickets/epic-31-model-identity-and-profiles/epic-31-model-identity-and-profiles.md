---
type: epic
title: "Model identity and profiles"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter-retrospective.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: ["xtask/model-profiles.toml", "xtask/model-currency.toml"]
after: []
status: in-progress
refined: true
priority: normal
risk: high
---

# Model identity and profiles

## Description

31.1–31.3 delivered model attribution, typed refusals and reviewed defaults. Two changes remain on the serving path: preserve existing wire behavior under profile resolution, then reject unsupported selections. The operator can review the OpenAI shutdown risk independently.

## Outcome

A manifest pin selects the intended model without a silent fallback. The operator can distinguish a compatibility regression, a deliberate refusal and a retirement notice.

## Requirements

R1 (parent R9; F1, F5): MAOS shall record requested and returned model identities separately alongside the exchange's validated usage.

R2 (parent R9; F2–F4): MAOS shall distinguish local pin refusals, malformed content and header-based retry advice.

R3 (parent R9; S3a): MAOS shall use the reviewed provider default only in the absence of a manifest pin.

R4 (parent R9; S3b): For admitted Anthropic requests, the shared sampling and thinking decision shall preserve pre-change request bytes.

R5 (parent R9; S3c): If a selected model lacks a valid profile, then MAOS shall refuse it before transport.

R6 (parent R9; S9): The operator shall review both OpenAI retirement exposures separately before the recorded shutdown date.

## Constraints

- Preserve 31.1–31.3: no aliases, no invented returned ID, no answer on mismatch, no partial success on malformed text, no body-derived retry delay. Preserve usage and cost evidence, existing receipts, collector override and unconfigured refusal.
- The currency allowlist grants permission; a family match never grants it. Preserve Gemini's configured-model restriction and existing output ceilings.
- No kernel edit, new dependency, feature, live provider call or spend. The 31.2 exception ended with that story. Keep the image cap unchanged.

## Preflight

- The [31.2 plan](tickets/story-provider-refusals-and-partial-answers-carry-the-right-type-plan.md) records 22,948 kernel tokei lines against 23,000, not the earlier estimate of 22,919. Re-measure at pickup.
- The [31.3 plan](tickets/story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md) records a full-resolver image failure and a corrected defaults-only runtime projection. The corrected image had 151,648 bytes of margin. Require parity with offline resolution and actual image evidence; do not assume the whole parser fits.
- `xtask/model-profiles.toml` records a 2027-01-14 shutdown for two IDs still allowed by `xtask/model-currency.toml`. Neither the offline gate nor this record proves live availability.

## Done when

- Demonstrate an admitted pin, an unpinned default and a refused unsupported model through serving and recording. Observe actual bytes, zero sends on refusal and unchanged usage/identity checks. Explain every permitted profile difference.
- Both OpenAI consumers have separate dated dispositions and escalation owners. A passing currency check alone is insufficient.
- Reconcile F1/F5 against 31.1 and F2–F4 against 31.2 at the retrospective. Record the exact revision, nonzero witness counts, review, unchanged kernel and image gate results under the initiative proof rules.

## Boundaries

No dialect change, new public error, profile discovery service, automated update, pin replacement or replay migration. 32.2 owns the report schema.

## Stories and review

31.4 and 31.6 start from 31.3. The retirement review is read-only. 31.5 uses the 31.4 resolver and 31.2's typed refusal. 32.1 consumes that validated decision without waiting for 31.6.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §§5.4, 5.11, 7, 9.
- predecessor — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter-retrospective.md`.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.

## Notes

- Decision (2026-12-14, operator): file the post-GA slices of Epic 27 as Epics 31–34 and close Epic 27; this epic takes S3a, S3b, S3c, S9 and the retrospective's attribution and provider-error findings.
- Decision (2026-12-15, delegated for 31.1): require an exact model match; approve no aliases. A missing or invalid returned id is unknown and refuses the answer after accounting for validated usage. Keep the already charged reservation if the model differs or cannot be identified. The serving host records the pair in an inference-attribution Transparency Log event; existing cost/inference schemas and historical receipts do not change. No kernel exception.
- Decision (2026-12-15, operator, 31.2 only): authorize the minimal kernel error and retry mapping and exact baseline re-pin, under the existing 23,000-line alarm. The local pin refusal is typed; retry delay uses the header, not the body. CI runs on the main landing only.
- Decision (2026-12-15, delegated for 31.3): embed the reviewed profile data and own its model in `maos-providers`; parse TOML through the existing `maos-bin` dependency for serving and the offline currency gate. No new dependency or feature.
- Decision: 2026-12-19 — The operator approved compatibility before policy. Keep future and unknown direct-driver test behavior through 31.4; isolate inheritance and refusal changes in 31.5 using `ModelPinRefused`. No new kernel arm.
- Decision: 2026-12-19 — Limit 31.6 to a reproducible offline retirement review. It reads the shipped profile and policy without waiting for the diff tool or touching the resolver. Escalate replacements, pricing and pinned behavior separately.
