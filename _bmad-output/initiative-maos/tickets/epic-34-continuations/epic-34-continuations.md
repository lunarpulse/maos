---
type: epic
title: "Continuations"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: []
after: []
status: dropped
refined: false
priority: deferred
risk: high
---

# Continuations

## Description

Dropped from this delivery. No approved MAOS-native caller needs assistant and tool history across inference calls. A Worker CLI session, an MCP call or another operator task does not establish that need.

## Outcome

No continuation data enters the current inference, logging or replay contracts. No multi-turn capability is claimed.

## Requirements

R1 (parked; S8): A future tool consumer shall reuse state only within the approved conversation and account binding.

R2 (parked; S8): Each additional provider shall demonstrate isolated, ordered continuation handling for a named consumer.

## Done when

No implementation exit applies. Reconsider only when the operator names a native consumer, provider, tool operation and mismatch policy. Identify the specific dialect and replay prerequisites then; do not require unrelated vendors.

## Boundaries

Keep artifacts memory-only. Never place bytes in prompts, logs or archives. A rate-bucket fingerprint is not proof of account identity. A future design must cover key rotation, principal and task isolation, prefix, tools, system prompt, model and provider changes. Report dropped state; never complete a turn that depends on discarded state. Persist only kind, digest and length for replay and refuse synthetic handles before live transport.

## References

- Parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9 and Notes.
- Original scope — [post-GA preflight](../epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md), cluster C.

## Notes

- Decision: 2026-12-19 — The operator removed both entries from delivery, superseding the deferred filing of 2026-12-14. Neither completion of another epic nor one tool turn authorizes further providers.
- Dropped: 34.1 (R1) — no approved first tool turn. Require the named consumer and evidence of an account-safe binding before re-filing.
- Dropped: 34.2 (R2) — no additional consumer. Require independent demand and reviewed per-version artifact rules for each provider, not a portfolio-wide rollout.
