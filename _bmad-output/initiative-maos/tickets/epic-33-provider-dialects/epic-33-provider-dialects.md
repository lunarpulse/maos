---
type: epic
title: "Provider dialects"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: []
after: []
refined: true
priority: normal
risk: medium
status: done
---

# Provider dialects

## Description

Serve the provider request shapes the profile file and the intent contract describe: OpenAI through the Responses API with no server-side storage, Kimi on Chat with its reasoning parameters, and Anthropic on its dated 2026-10-21 version as its own reviewed change.

## Outcome

Pinned OpenAI, Kimi and Anthropic models are called the way their current vendor documentation requires, with typed, sanitized refusals and the returned model and receipt checks intact.

## Requirements

R1 (parent R9; design S5, Q7): OpenAI Responses calls send the resolved model with `store:false`, handle incomplete output including empty text with usage, and refuse invalid requests with a generic typed error; the returned-model and receipt checks of the recorded path remain.

R2 (parent R9; design S5): Kimi stays on Chat with `max_completion_tokens` and reasoning effort, fixed sampling parameters omitted.

R3 (parent R9; design S7, Q2): The Anthropic version flip to `2026-10-21` is its own reviewed change with reviewed goldens, after request cleanup.

## Constraints

Requires Epic 31's profile file and resolver and Epic 32's intent contract. Zero kernel growth unless a ruling says otherwise (new typed provider errors need exhaustive kernel arms). `store:false` is not a claim that every vendor retention is off. Goldens are reviewed, never re-blessed. No live call, no spend.

## Preflight

Re-measured at `f9d3a8b9` (record: `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`, cluster B). `OpenAiProvider` serves OpenAI and Kimi on `/v1/chat/completions` today; S5 is M but can reach L if the receipt and evaluation-protocol path is coupled, so Responses and Kimi are separate stories. The version header is still `2023-06-01`; Anthropic evaluation comparability can change with S7.

## Done when

- Every story's exit passes hermetically at landing with the exact revision and limits recorded.
- A retrospective of this epic is recorded.

## Boundaries

No dialect framework, no runtime discovery, no streaming, no continuation behavior.

## Stories and review

33.1 Responses; 33.2 Kimi; 33.3 the Anthropic flip, reviewed on its own.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §§2, 5.3, 7, 9.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.

## Notes

- Decision (2026-12-14, operator): file these slices; the epic waits for 31.4 and 32.1.
- Open question: whether all eligible OpenAI pins move to Responses at once or by profile.
- Decision (2026-12-17, delegated for 33.2): Kimi field semantics come from checked-in reviewed documentation and profile data only (no network); a missing fact is a reviewed profile entry citing the profile's vendor URL, else refuse. The Kimi dialect (`max_completion_tokens`, temperature omitted) applies to every Kimi request, with reviewed pre-cutover goldens and a structural delta test; non-Kimi bytes are byte-identical; unsupported efforts are recorded, never mapped to a neighbor. `risk` medium, `hitl` false.
