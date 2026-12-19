---
type: epic
title: "Reasoning intent, Applied and replay"
parent: initiative-maos
covers: ["R9"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md"]
companions: ["tests/judge-config.toml"]
after: []
refined: true
priority: normal
risk: high
---

# Reasoning intent, Applied and replay

## Description

Use 31.5's validated model selection on existing endpoints. Keep a provider's incomplete response distinguishable from a usable answer. Make the judge report what actually happened, including when the evidence cannot say.

## Outcome

An operator can explain an incomplete answer's cost and tell an observed judge setting from a request or a historical unknown.

## Requirements

R1 (parent R9; S4): When a provider responds, MAOS shall expose the applied settings, completion status and accounted usage to the caller.

R2 (parent R9; Q3): The judge report shall distinguish recorded settings from unrecorded or mixed evidence.

R3 (parked; S6): A future journey recording format shall detect drift from the recorded plan.

R4 (parent R9; S6): When historical evidence lacks applied settings, replay shall report them as unrecorded without modifying the evidence.

## Constraints

- Preserve manifest and judge pins, retry and token ceilings, exact returned-model checks, usage accounting and disclosure limits. No kernel edit, new dependency, live provider run or spend.
- Never reinterpret historical requests, seeds or model capabilities as observations. Preserve strict archive validation, existing receipts, frozen packet bytes, label custody and prompt-version checks.
- Existing policy for unsupported thinking-off requests applies: refuse for judges and short classifiers; record any permitted degradation elsewhere. Near-off is not off.

## Preflight

The [post-GA review](../epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md), cluster B, separates journey cassettes, strict Spirit archives and frozen packets. The current judge configuration requests sampling parameters that are not necessarily transmitted. A report boolean cannot encode missing evidence. Change the producers and readers together, not the historical files.

## Done when

- A hermetic capped response reaches each of the seven callers with one accounted usage total and no false success. A complete control remains usable. Observe actual settings on the current endpoint.
- Compare the judge request, sidecar and report for observed, omitted, mixed and missing settings. Replay original archives unchanged; reject altered receipts or packets. No migration is needed.
- Record nonzero witness counts, exact revision, review and retrospective under the initiative proof rules. A zero-match filter is not evidence.

## Boundaries

No cassette v2 writer, historical backfill, archive rewrite, new provider dialect, continuation state, workload budget redesign or new public diagnostic taxonomy.

## Stories and review

32.1 follows 31.5 because the same provider path resolves model policy and intent. It owns caller outcomes and the distinction between applied and unrecorded data. 32.2 owns the only judge schema change and proves read-only replay compatibility.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R9.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §§5.2, 5.7, 7, 9.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`.

## Notes

- Decision (2026-12-14, operator): file these slices; this epic waits for Epic 31's profile file and resolver (31.3, 31.4).
- Decision: 2026-12-19 — Require all seven callers, including Mira, Nash and the judge, to handle incomplete results before consuming text. Reuse existing failure surfaces. Require a separate ruling if the plan cannot avoid a kernel change.
- Decision: 2026-12-19 — Supersede the original dependency with 31.5 before 32.1. Preserve the existing report contract until 32.2; never label an inferred value as newly observed.
- Dropped: R3 (32.3) — no current consumer requires strict plan comparison. Reconsider only with a named journey reader and evidence that existing replay cannot detect a consequential mismatch.
- Dropped: 32.4 as a separate change — 32.2 owns R4. Retain hash-bound v1 evidence; a new writer needing additional fields requires a separate decision.
