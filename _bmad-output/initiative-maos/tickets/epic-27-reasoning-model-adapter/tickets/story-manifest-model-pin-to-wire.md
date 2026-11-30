---
id: 1
type: story
title: "Manifest model pin reaches the wire"
parent: epic-27-reasoning-model-adapter
covers: ["R1"]
sources: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md]
companions: []
after: []
refined: true
hitl: false
risk: high
---

# Manifest model pin reaches the wire

## Description
Manifest model pin reaches the wire.

## Requirements
Verify: cargo test -p maos-bin --test manifest_model_pin_s1

The following criteria refer individually to the verbatim approved source, not to a rewritten substitute:
- AC1 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, item 1.
- AC2 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, item 2.
- AC3 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, item 3.
- AC4 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, item 4.
- AC5 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, item 5.
- AC6 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, item 6.

## Boundaries
Preserve the original story's decision rulings, controls, proof boundaries, and exclusions in its source.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md, Requirements
- source — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md, Acceptance Criteria, Decisions and current closure/review notes
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- PR #66 (4c167d7f) closes S-7a A: known-provider pins validated irrespective of registration. S-7b B accepts four existing reviews; GLM is not independent. Shell-entry negative-control gap remains LOW. Original kernel pin 26062 → 26061. Hosted run 43571926114 job 132377962257 at 650efcff mapped 7/7 workspace target, not standalone or GA evidence; author closure run 1,240 maos-bin tests; see tracker and _bmad-output/implementation-artifacts/27-1-pin-closure-evidence/README.md.
