---
type: epic
title: "Spirit prompt adoption"
parent: initiative-maos
covers: ["R8"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md"]
companions: ["docs/testing/proof-contract.md"]
after: []
refined: true
priority: small
risk: medium
status: done
---

# Spirit prompt adoption

## Description

Carry the two successful 28.4 evaluation revisions into the production paths. This is a change to what the host sends, not a new acquisition or a release decision.

## Outcome

Operators get Mira's measured extraction instructions and Nash's measured phrasing instructions; reviewers can still reproduce the meaning of an older archive.

## Requirements

R1 (parent R8): Production sends and identifies the exact two measured v2 templates, preserving existing task, inference and storage contracts.

R2 (parent R8): Strict replay binds each revision to its own template, packet and evidence. New admissions use v2 only; hermetic witnesses and the published proof contract distinguish production adoption from the earlier measurements.

## Constraints

Offline, no new spend, no kernel/WIT, dependency, environment or gate changes. Do not edit frozen inputs or treat historical results as v2 results.

## Preflight

At `57df2f99`, 28.4's dated acquisitions and the operator's 2026-12-12 ruling supply the prerequisite: passing Mira and Nash strict replays, one local draw per cell. Production still selects v1. No need to wait on another 28.4 run, Hello, Orchestrator, release or hosted CI. 29.2 provides a custody regression witness, not an adoption prerequisite. The [30.1 plan](tickets/story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts-plan.md) inventories request selectors, historical pins, seed replay, frozen packets and the exact exits. The medium risk is accidentally scoring a v1 archive with v2 bytes; test both pairings and reject mixed identities.

## Done when

- Captured production requests and published versions match the measured templates; unchanged parsers and storage contracts still hold.
- Synthetic v1 archives replay strictly, fresh historical admissions are refused, and v2 evaluation captures match production.
- The plan's hermetic package, host, custody, proof and ticket-tree exits pass at landing. Record exact revision, executed tests and limits; do not substitute a live run.

## Boundaries

No new holdout, label, adjudication, authenticated hosted claim, smoke authorization, Hello/Orchestrator promotion or separate 29.2 ledger expansion.

## Stories and review

30.1 [Mira signal-v2 and Nash phrasing-v2 become the production prompts](tickets/story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts.md) — one story; review the shared production/replay selector and historical negative controls together.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`, R8.
- evidence — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md`, “Mira v2 and Nash v4 acquisitions (2026-12-12)”.
- proof contract — `docs/testing/proof-contract.md`, standing local verification set.

## Notes

- Decision (operator, 2026-12-12): adopt both measured prompts together, separately from evaluation. No open D-row.
- Forecast: +0 kernel lines (+0.000 kLOC); inspected touched Spirit, replay and witness files. Expected 22,919 tokei; 81 below the 23,000 alarm, envelope 24,000.

## Closure (2026-12-13)

Story 30.1 adopted Mira `signal-v2` and Nash `phrasing-v2`; historical v1 replay remains available. The [story plan](tickets/story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts-plan.md#closure-evidence-2026-12-13) records the supplied local verification, review fixes and limits; the [retrospective](epic-30-spirit-prompt-adoption-retrospective.md) records the acceptance and residuals. Hosted CI and post-adoption live smoke were not run.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.
