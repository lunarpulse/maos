---
type: epic
title: "Reasoning intent, Applied and replay"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: []
after: []
refined: false
priority: normal
risk: high
---

# Reasoning intent, Applied and replay

## Description

Callers say what they want from a reasoning model (how much thinking, how deterministic); the provider layer records what it actually applied; an empty or incomplete answer is a typed outcome that every caller handles after accounting; and replay evidence says honestly which of those settings were recorded and which were not.

## Outcome

Every model call can be explained after the fact: intent, what was applied, what was degraded, what it cost, and whether the answer was complete. Historical replay evidence is never presented as newly observed wire behavior.

## Requirements

R1 (parent R9; design S4, 27.2 deferral): The domain contract carries reasoning and determinism intent and `Applied` (including an explicit unrecorded variant), preserves the optional reasoning-token breakdown that 27.2 deferred, without double billing, thinking is resolved before sampling, a thinking-only token-cap exhaustion returns an incomplete result with its usage, and Researcher, Hello, Butler, Orchestrator, Mira, Nash and the judge each fail or proceed explicitly on empty or incomplete text after accounting, with current total ceilings kept.

R2 (parent R9; design S4 judge contract, Q3): The judge contract becomes prefer-greedy with the recorded `Applied`, the judge-config gate, the evaluation report and the distill sidecar accept truthful null-with-reason provenance, and no consumer infers sampling from a model list.

R3 (parent R9; design S6, §5.7): Journey cassettes record the canonical plan digest, `Applied`, the optional reasoning-token breakdown (never invented for historical entries) and the incomplete stop; existing entries are labeled unrecorded-v1 or seed and are the only ones that skip strict plan comparison.

R4 (parent R9; design S6, Epic 28/29 evidence): The strict Spirit replay archive keeps its externally hash-bound bytes and truthful unrecorded semantics, or gets a separately versioned migration; frozen packets stay byte-exact.

## Constraints

Zero kernel growth unless a ruling in the story says otherwise (the design estimates ten kernel lines; the actual delta is unmeasured, and the exhaustive error mapping and the logged intent both sit in the kernel against 81 lines of headroom). Frozen evaluation packets, label custody and archive SHA receipts are never rewritten. No live call, no spend.

## Preflight

Re-measured at `f9d3a8b9` (full record: `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`, cluster B). The design's M estimate for S4 and S6 is too small: the Spirit archive (`maos.spirit-replay-archive.v1`), distill and halt readers, the judge-config gate and the evaluation report are new consumers, Mira and Nash are new callers, and three artifact families (journey cassettes, Spirit archives, frozen packets) have different trust properties and must not be bulk-rewritten.

## Done when

- Every story's exit passes hermetically at landing with the exact revision and limits recorded.
- Intent, applied settings and incomplete outcomes are observable for every caller, and no replay consumer presents unrecorded history as observed.
- A retrospective of this epic is recorded.

## Boundaries

No new dialect (Epic 33), no continuation bytes (Epic 34), no profile file or resolver (Epic 31), no relabeling of old live captures as authenticated plans.

## Stories and review

32.1 the contract and callers; 32.2 the judge and evaluation protocol, which lands after 32.1 and keeps every intermediate revision honest; 32.3 the journey cassette; 32.4 the Spirit archive, which waits for a ruling on historical readability.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §§5.2, 5.7, 7, 9.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.

## Notes

- Decision (2026-12-14, operator): file these slices; this epic waits for Epic 31's profile file and resolver (31.3, 31.4).
- Open question (settled for 32.1 by the 2026-12-17 delegated decision below): whether Mira and Nash need typed incomplete diagnostics beyond their existing empty-text refusals.
- Open question: whether historical Spirit archives stay readable as unrecorded or get a separately versioned migration (32.4).
- Decision (2026-12-17, delegated for 32.1): zero kernel source. The measured kernel delta of the designed route (response fields, new error variants) is about 14-22 lines [INFERENCE] and changes the pinned hash of `inference/mod.rs`, so it is not taken; intent and `Applied` live in `maos-domain` (request side and the 31.1 observation slot), providers publish them, `ModelAttributionPort` journals them in its existing telemetry frame, and a thinking-only cap exhaustion is `Ok` with `MaxTokens` and empty text (no new `StopReason` or error variant). If a criterion cannot be met without kernel src, the story stops as `blocked on operator ruling for kernel exception`. Mira and Nash keep their existing empty-text refusals and wording (frozen replay evidence), with witness tests only. The attribution frame grows additive keys and keeps its v1 name. `hitl` is false for 32.1; the plan and done checkpoints stay on.
