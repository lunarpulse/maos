---
title: "Manifest model pin reaches the wire"
type: feature
ticket: 1
status: done
context: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md]
---

## Intent
Manifest model pin reaches the wire. Preserve the criteria and rulings in the frozen source.

## Boundaries & Constraints
PR #66 (4c167d7f) closes S-7a A: known-provider pins validated irrespective of registration. S-7b B accepts four existing reviews; GLM is not independent. Shell-entry negative-control gap remains LOW. Original kernel pin 26062 → 26061. Hosted run 43571926114 job 132377962257 at 650efcff mapped 7/7 workspace target, not standalone or GA evidence; author closure run 1,240 maos-bin tests; see tracker and _bmad-output/implementation-artifacts/27-1-pin-closure-evidence/README.md.

**RULED 2026-12-06 — attribution:** record the provider-requested model and provider-returned model separately; refuse an unapproved mismatch. Never retroactively authenticate or reclassify prior receipts. The fix is not asserted landed; its post-GA slice ownership is [OPEN] in the epic Notes, with the operator accountable.

## Tasks & Acceptance
The original _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-1-manifest-model-pin-to-wire.md Acceptance Criteria and tasks remain the source of record; see the story leaf for individual criterion references.

## Implementation Notes
Historical status is from the frozen sprint tracker; source story headers and earlier review notes may be stale. No new acceptance or replay is asserted by this migration.

## Verification
cargo test -p maos-bin --test manifest_model_pin_s1
