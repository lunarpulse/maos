---
id: 1
type: story
title: "Mira signal-v2 and Nash phrasing-v2 become the production prompts"
parent: epic-30-spirit-prompt-adoption
covers: ["R1", "R2"]
after: []
refined: true
hitl: false
risk: medium
---

# Mira signal-v2 and Nash phrasing-v2 become the production prompts

## Description

Send the instructions measured in 28.4 when the host asks Mira to extract a signal or Nash to phrase a fix. Keep the evidence for previous instructions reproducible without making those instructions available for new collections.

## Acceptance criteria

1. **Production request and version** (R1). **Given** a capturing inference port, prose incident and Nash advisory, **when** the ordinary production entry points run, **then** Mira sends exactly `signal-v2.txt` followed by the incident and identifies `signal-v2`; Nash sends exactly `phrasing-v2.txt` followed by the existing rendered facts and identifies `phrasing-v2`. Assert the independently pinned bytes, not just a prefix compared with itself. Direct JSON still bypasses inference; typed abstentions, malformed/refused replies, deterministic no-port behavior, Mira memory keys, response shapes and both `anthropic.claude-haiku-5-5` manifest pins are unchanged. Only Nash's proposed fix may change.
2. **Historical evidence is not a collection option** (R2). **Given** current and historical synthetic archives, **when** strict replay resolves their identities, **then** V2 uses the production bytes and version from one source per Spirit; V1 uses its historical file, version, template SHA and packet. Both v1 synthetic replay witnesses pass; mixed/unknown identities and altered requests fail. New admissions/collections refuse historical pairs before dispatch.
3. **Pins agree with behavior** (R1, R2). **Given** the plan's consumer inventory, **when** tests and the standing proof contract are exercised, **then** every current-production hash/version assertion agrees with v2 and no current documentation describes v1 as production. Historical pins, provenance, archived results and frozen corpus bytes remain attributable to their original pair.
4. **Evidence is bounded** (R2). **Given** the 2026-12-12 local operator measurements with independent agent-family labels/adjudication and one draw per cell, **when** adoption evidence is recorded, **then** it identifies those measurements (Mira 71/72 cells, 11/12 rows, 2/2 abstentions; Nash all gates), separately from new hermetic checks. No new paid measurement or variance claim. A post-adoption live smoke is optional, unauthorized and not an exit.
5. **Scope and exit** (R1, R2). **Given** the recorded baseline, **when** the hermetic commands and kernel checks in the plan run at landing, **then** the named witnesses and ticket-tree check pass, kernel tokei stays 22,919 and no kernel, WIT, dependency, environment or gate change appears.

## Boundaries

Do not widen a parser, introduce a production revision switch, migrate persisted records, re-record a cassette, or relabel old captures. Do not modify prompts to fit a test, spend a grant, or imply hosted or release approval.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-30-spirit-prompt-adoption/epic-30-spirit-prompt-adoption.md`, R1–R2.
- measured evidence — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md`, dated Mira and Nash acquisitions.
- implementation and exit — [30.1 plan](story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts-plan.md).

## Notes

- Decision (operator, 2026-12-12): the two promotions are approved; a new measurement is not. Historical v1 reports retain their measured misses.
