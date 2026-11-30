---
id: 2
type: story
title: "Provider usage is accurately accounted"
parent: epic-27-reasoning-model-adapter
covers: ["R2"]
sources: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md]
companions: []
after: []
refined: true
hitl: false
risk: high
---

# Provider usage is accurately accounted

## Description
Provider usage is accurately accounted.

## Requirements
Verify: cargo test -p maos-providers --test usage_s2

The following criteria refer individually to the verbatim approved source, not to a rewritten substitute:
- AC1 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md, Acceptance Criteria, item 1.
- AC2 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md, Acceptance Criteria, item 2.
- AC3 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md, Acceptance Criteria, item 3.
- AC4 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md, Acceptance Criteria, item 4.
- AC5 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md, Acceptance Criteria, item 5.

## Boundaries
Preserve the original story's decision rulings, controls, proof boundaries, and exclusions in its source.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md, Requirements
- source — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md, Acceptance Criteria, Decisions and current closure/review notes
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Done under 2026-11-21 local-evidence ruling: independent static AC review and orchestrator standalone 16/16 on 008a3856; Gemini planted-red and restore recorded in the source evidence. Hosted 43571926114 job 132377962257 on 650efcff 16/16 is earlier workspace-target proof, not a standalone or GA-candidate run. Canned transport does not prove billing reconciliation; reasoning token breakdown deferred to S4.
