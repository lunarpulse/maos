---
id: 1
type: story
title: "Spirit evaluation protocol"
parent: epic-28-spirit-prompts-and-evaluation
covers: ["R1"]
sources: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md]
companions: []
after: ["27.2"]
refined: true
hitl: false
risk: high
---

# Spirit evaluation protocol

## Description
Spirit evaluation protocol.

## Requirements
Verify: cargo test -p xtask --test spirit_eval_protocol_28_1

The following criteria refer individually to the verbatim approved source, not to a rewritten substitute:
- AC1 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 1.
- AC2 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 2.
- AC3 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 3.
- AC4 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 4.
- AC5 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 5.
- AC6 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 6.
- AC7 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 7.
- AC8 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 8.
- AC9 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, item 9.

## Boundaries
Preserve the original story's decision rulings, controls, proof boundaries, and exclusions in its source.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation.md, Requirements
- source — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-1-spirit-evaluation-protocol.md, Acceptance Criteria, Decisions and current closure/review notes
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- PR #22 landed fad08ae0; discipline run 43823765832. Pre-landing run 43770006257 at 6c47f02b accepted on 2026-11-18 as equivalent original AC5 evidence only; no authority for a new paid run. Six record-only findings: incomplete candidate metrics; invalid format errors/missing floors; out-of-range calibration minimum; prompt version/hash identity; invalid or unruled floor record; missing composition-level fallback coverage. Seed-model exception under AC3 is unresolved. Local evidence does not close these.
- Open work (migration hold lifted 2026-11-30 by operator for local work; merge only after the v1.1.0 tag): the six record-only review findings, independent disposition and closing proof under the AC3 ruling below.
- Decision (operator 2026-11-30): AC3 has no seed-model exemption; the Orchestrator's hand-authored seed must satisfy the manifest model-match rule or its evidence is not counted as live provenance.
