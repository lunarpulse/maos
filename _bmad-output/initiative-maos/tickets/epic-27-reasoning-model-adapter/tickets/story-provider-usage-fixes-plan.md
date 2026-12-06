---
title: "Provider usage is accurately accounted"
type: feature
ticket: 2
status: done
context: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md]
---

## Intent
Provider usage is accurately accounted. Preserve the criteria and rulings in the frozen source.

## Boundaries & Constraints
Done under 2026-11-21 local-evidence ruling: independent static AC review and orchestrator standalone 16/16 on 008a3856; Gemini planted-red and restore recorded in the source evidence. Hosted 43571926114 job 132377962257 on 650efcff 16/16 is earlier workspace-target proof, not a standalone or GA-candidate run. Canned transport does not prove billing reconciliation; reasoning token breakdown deferred to S4.

**RULED 2026-12-06 — attribution:** record the provider-requested model and provider-returned model separately; refuse an unapproved mismatch. Never retroactively authenticate or reclassify prior receipts. The fix is not asserted landed; its post-GA slice ownership is [OPEN] in the epic Notes, with the operator accountable.

## Tasks & Acceptance
The original _bmad-output/initiative-maos/archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md Acceptance Criteria and tasks remain the source of record; see the story leaf for individual criterion references.

## Implementation Notes
Historical status is from the frozen sprint tracker; source story headers and earlier review notes may be stale. No new acceptance or replay is asserted by this migration.

## Verification
cargo test -p maos-providers --test usage_s2
