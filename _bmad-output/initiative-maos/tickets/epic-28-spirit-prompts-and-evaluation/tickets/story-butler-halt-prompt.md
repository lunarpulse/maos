---
id: 2
type: story
title: "Butler halt prompt and live baseline"
parent: epic-28-spirit-prompts-and-evaluation
covers: ["R2"]
sources: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md]
companions: []
after: ["27.1", "27.2"]
refined: true
hitl: true
risk: high
---

# Butler halt prompt and live baseline

## Description
Butler halt prompt and live baseline.

28.1 dependency is its ruled schema and AC1 landing, not closure of the 28.1 story.

## Requirements
Verify: cargo test -p butler --test halt_live_baseline_28_2; MAOS_INFERENCE_MODE=replay maos eval halt --class butler

The following criteria refer individually to the verbatim approved source, not to a rewritten substitute:
- AC1 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 1.
- AC2 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 2.
- AC3 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 3.
- AC4 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 4.
- AC5 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 5.
- AC6 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 6.
- AC7 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 7.
- AC8 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, item 8.

## Boundaries
Preserve the original story's decision rulings, controls, proof boundaries, and exclusions in its source.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation.md, Requirements
- source — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md, Acceptance Criteria, Decisions and current closure/review notes
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Done under 2026-11-21 local-evidence ruling, not new hosted or paid evidence. PR #22 fad08ae0; run 43770006257 k=5 Haiku: precision and recall 1.0, no format errors or flips, floors 0.90/0.90/0.85; 15 distinct halts, same families and one model. Packaged replay and Wilson plant/restore receipts contributed to closure. 28.1 ruled schema and AC1 landed; 28.1 itself remains in progress.
