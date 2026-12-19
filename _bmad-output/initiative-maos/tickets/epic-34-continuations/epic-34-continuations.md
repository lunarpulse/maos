---
type: epic
title: "Continuations"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: []
after: []
refined: true
priority: deferred
risk: high
status: done
---

# Continuations

## Description

Carry a provider's reasoning and tool state across turns safely: opaque vendor artifacts stay in memory, are bound to the conversation prefix and the account, are dropped and recorded when the binding no longer holds, and never reach a log or a replay file as bytes.

## Outcome

The first multi-turn or tool consumer of the MAOS inference port can complete a real tool turn on one provider, and other vendors' continuation kinds follow with the same contract.

## Requirements

R1 (parent R9; design S8, §5.6): One approved MAOS-native consumer completes a tool turn on one provider with the ordered vendor artifacts reaching the transport; a changed prefix, tools, system prompt, provider, model or account drops the artifact and `Applied` records the drop, and a turn that needs the dropped state does not report success.

R2 (parent R9; design S8): The remaining vendor kinds (Anthropic thinking blocks, OpenAI output items, Gemini signed parts, Kimi full assistant messages) follow the same contract; replay stores only kind, digest and length and refuses a synthetic handle before live transport; one principal's continuation is never reused by another.

## Constraints

Deferred until an approved consumer exists. Epic 33 must precede it for the selected provider (and 34.2 needs all of 33.1–33.3). Trigger: a MAOS-native Spirit, task or session passes an assistant and tool history through the inference port; a Worker CLI session, an MCP call or a second operator task alone is not the trigger, because those do not put a provider conversation through this port. Requires Epic 32 (`Applied`, cassette) and, per provider, Epic 31 profiles and Epic 33 dialects. Memory-only artifacts, no artifact bytes in logs, zero kernel growth unless ruled.

## Preflight

Re-measured at `f9d3a8b9` (record: `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`, cluster C). The premise stands: `InferencePort::complete` takes one prompt string and returns text, stop reason, usage and attribution. The design's L estimate holds for the whole slice, which is why it is cut into a tracer and vendor extensions.

## Done when

- The trigger is met by a ruling that names the consumer, provider and tool operation; both stories' exits pass hermetically at landing.
- A retrospective of this epic is recorded.

## Boundaries

No consumer is chosen here; no streaming; no continuation of Worker CLI conversations.

## Stories and review

34.1 the tracer (needs the consumer ruling); 34.2 vendor extensions.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §5.6, §7.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.

## Notes

- Decision (2026-12-14, operator): file the slice as a deferred epic with an explicit trigger.
- Open question: which consumer, provider and tool operation come first, and whether a binding mismatch fails the turn or starts a fresh one.
- Open question: the account-isolation basis, since the existing credential fingerprint is a 64-bit rate-bucket value, not a proven vendor account identity.
