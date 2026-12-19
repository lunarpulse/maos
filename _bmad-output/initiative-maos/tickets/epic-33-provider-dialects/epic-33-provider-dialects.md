---
type: epic
title: "Provider dialects"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: []
after: []
status: dropped
refined: false
priority: deferred
risk: medium
---

# Provider dialects

## Description

Dropped from this delivery. None of the three proposals identifies a compatibility failure that requires changing the current endpoint or API version now. A retirement warning alone does not select a replacement protocol.

## Outcome

Existing clients keep their current dialects. No new provider capability is claimed.

## Requirements

R1 (parked; S5, Q7): Any future OpenAI Responses request shall disable storage with `store:false`.

R2 (parked; S5): Any future Kimi reasoning request shall use documented Chat parameters for its exact pin.

R3 (parked; S7, Q2): Any future Anthropic version change shall receive separate review against request captures and judge evidence.

## Done when

No implementation exit applies. The three dropped entries do not block R9 or count as delivered. Reconsider one provider at a time with affected pins, dated vendor evidence and a failing offline fixture.

## Boundaries

No endpoint switch, version bump, live re-recording, spend or change to attribution, usage and receipt checks. `store:false` is not a blanket retention guarantee.

## References

- Parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9 and Notes.
- Original scope — [post-GA preflight](../epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md), S5 and S7.

## Notes

- Decision: 2026-12-19 — Operator scope replaces the 2026-12-14 filing. Remove all delivery dependencies; any new work must name the affected caller and applicable 32.1 outcome checks.
- Dropped: 33.1 (R1) — no approved OpenAI pin migration. Reconsider with an explicit routing decision, incomplete-with-usage and receipt tests, and sanitized invalid-request handling. Keep Kimi separate.
- Dropped: 33.2 (R2) — no demonstrated need for the Kimi effort change. Require a documented pin-specific failure and a Chat capture proving token cap, effort and sampling omissions.
- Dropped: 33.3 (R3) — a proposed `2026-10-21` header is not itself a compatibility requirement. Retain `2023-06-01`; require dated support evidence, reviewed golden differences and 32.2 judge comparability before a separate change.
