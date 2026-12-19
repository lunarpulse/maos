---
type: epic
title: "Model identity and profiles"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter-retrospective.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: []
after: []
refined: true
priority: normal
risk: high
status: done
---

# Model identity and profiles

## Description

Epic 27 made the manifest model pin reach the wire and fixed usage counting. This epic makes the model identity trustworthy end to end and moves model facts out of code: what was requested and what the provider returned are recorded apart, provider-local refusals carry the right type, defaults and per-family behavior live in a reviewed profile file, and ids nobody declared are refused before any network call.

## Outcome

An operator can tell, for every provider call, which model was asked for and which one answered, and a mismatch is a refusal rather than a silent attribution. Model defaults and reasoning behavior are data under review, not literals in the composition root.

## Requirements

R1 (parent R9; 2026-12-06 attribution ruling; E27 retrospective F1, F5): Record the provider-requested model and the provider-returned model separately for every provider path, refuse an unapproved mismatch, never invent a returned id, never retroactively authenticate earlier receipts, and observe the cost frame (model, input and output tokens) in the witnesses.

R2 (parent R9; E27 retrospective F2–F4): Pin rejection before transport, partial Anthropic text and a lost retry hint fail or carry their own typed, observable meaning instead of a Serde error, a partial success or a body-derived delay.

R3 (parent R9; design S3a, Q6): A reviewed profile file carries each provider's default model; served-model precedence is manifest pin, then profile default, then unconfigured; the currency gate follows the file; request bodies are unchanged.

R4 (parent R9; design S3b, Q4–Q5): One resolver decides sampling and the Anthropic off switch, replacing the three exact-id stop-gaps, with byte-identical request bodies for every currently admitted input and judge provenance read from the same resolution.

R5 (parent R9; design S3c, Q1): An id with no declared family and no exact entry, or below a family baseline, is refused before any network call, with a deterministic resolved-facts diff governed by declared expected changes.

R6 (parent R9; design S9): A written, reproducible model-profile steward procedure runs outside the runtime and escalates default, price, pinned-behavior and retirement changes.

## Constraints

Plan zero kernel growth: the kernel is at 22,919 tokei lines against the 23,000 alarm, and even a line-neutral edit changes the pinned kernel hash. Where a slice needs a kernel error arm or cost-frame field, it carries an operator ruling before building. No new dependency or feature without a ruling (the profile file's parser needs one for `maos-providers`). No live provider call and no spend in any exit. Request bodies of currently admitted inputs stay byte-identical unless a story says otherwise.

## Preflight

Re-measured at `f9d3a8b9` on 2026-12-14 (full record: `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`, cluster A). F1–F5 of the Epic 27 retrospective all still hold; Anthropic now extracts the validated returned model while OpenAI-compatible, Gemini and Ollama still attribute the requested id; the newer `complete_recorded` paths already demand exact request/response equality. Defaults live at `crates/maos-bin/src/main.rs:20285-20292` and are also consumed by admission and the eval collector (which deliberately overrides the orchestrator model), so 31.3 is L rather than M.

## Done when

- Every story's exit passes hermetically at landing and records the exact revision and limits; no kernel growth, or an explicit ruled exception recorded in the story.
- The Epic 27 retrospective's open items F1–F5 are each closed by a story here or explicitly accepted with a dated decision.
- A retrospective of this epic is recorded.

## Boundaries

No Responses or Kimi dialect (Epic 33), no intent/`Applied` contract or cassette schema (Epic 32), no continuations (Epic 34), no runtime model discovery, no streaming.

## Stories and review

31.1 attribution first (riskiest identity boundary, ruled policy); 31.2 provider-error fidelity in the same kernel-boundary lane; 31.3 profile file and defaults (cut over atomically with the currency gate and the collector); 31.4 resolver; 31.5 refusal and diff; 31.6 steward. 31.1 and 31.2 form one ordered lane because both may touch the kernel inference boundary.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §§5.4, 5.11, 7, 9.
- predecessor — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter-retrospective.md`.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.

## Notes

- Decision (2026-12-14, operator): file the post-GA slices of Epic 27 as Epics 31–34 and close Epic 27; this epic takes S3a, S3b, S3c, S9 and the retrospective's attribution and provider-error findings.
- Decision (2026-12-15, delegated for 31.1): require an exact model match; approve no aliases. A missing or invalid returned id is unknown and refuses the answer after accounting for validated usage. Keep the already charged reservation if the model differs or cannot be identified. The serving host records the pair in an inference-attribution Transparency Log event; existing cost/inference schemas and historical receipts do not change. No kernel exception.
- Decision (2026-12-15, operator, 31.2 only): authorize the minimal kernel error and retry mapping and exact baseline re-pin, under the existing 23,000-line alarm. The local pin refusal is typed; retry delay uses the header, not the body. CI runs on the main landing only.
- Decision (2026-12-17, delegated for 31.5): an unknown model is a provider-local refusal that reuses 31.2's typed pin refusal (`ModelPinRefused`, or `Unconfigured` for an unpinned configured model), with no new public or kernel error variant and no kernel growth; if reuse proves impossible the ticket blocks on an operator ruling. The refusal sits at the shared provider boundary (`validate_request_model`) so admission-registered drivers, direct driver use and the evaluation, collector and judge paths are all covered, each provider family with a zero-transport-call witness and no new dependency or feature. Forward inheritance changes today's unknown-id behavior: grammar ids above a family baseline are admitted with family facts; ids with no family and no exact entry, or below a baseline, are refused; ids the currency list admits and every provider default stay admitted. The resolved-facts diff is an xtask-side deterministic test target (`model_profile_diff_s3c`) over a checked-in probe set, golden and expected-changes file, with no runtime use and no new CI wiring. Mythos ids are unknown and refused (31.4's accepted regression is now a refusal).
- Decision (2026-12-15, delegated for 31.3): embed the reviewed profile data and own its model in `maos-providers`; parse TOML through the existing `maos-bin` dependency for serving and the offline currency gate. No new dependency or feature.
- Decision (2026-12-17, delegated for 31.6): the steward procedure is a written runbook (`docs/runbooks/model-profile-steward.md`) plus local deterministic tooling under `xtask` (target `model_profile_steward_s9`), run outside the runtime by a person or by a scheduled job the operator configures later; this story creates no scheduled job, no CI wiring, no network collection and no spend, and evidence collection is manual with dated evidence files supplied by the steward as input, whose shape and dates the tooling validates offline; runtime discovery stays excluded. Regeneration of the 31.5 golden and the steward baseline is a library module plus an `#[ignore]`d test helper (no new `xtask` subcommand, no gate registry edit) and refuses when the diff contains changes not declared in the expected-changes files. Any change to a provider default model, a price, a pinned behavior (sampling or thinking off switch) or a retirement is classified `escalate` and needs a named human approver in a checked-in decision file; the tooling never writes it and never auto-approves. If the helper cannot avoid a subcommand, CI hook, network or clock, the build blocks on an operator ruling.
