---
title: "Butler halt prompt and live baseline"
type: feature
ticket: 2
status: done
context: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md]
---

## Intent
Butler halt prompt and live baseline. Preserve the criteria and rulings in the frozen source.

## Boundaries & Constraints
Done under 2026-11-21 local-evidence ruling, not new hosted or paid evidence. PR #22 fad08ae0; run 43770006257 k=5 Haiku: precision and recall 1.0, no format errors or flips, floors 0.90/0.90/0.85; 15 distinct halts, same families and one model. Packaged replay and Wilson plant/restore receipts contributed to closure. 28.1 ruled schema and AC1 landed; 28.1 itself remains in progress.

## Tasks & Acceptance
The original _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-2-butler-halt-prompt.md Acceptance Criteria and tasks remain the source of record; see the story leaf for individual criterion references.

## Implementation Notes
Historical status is from the frozen sprint tracker; source story headers and earlier review notes may be stale. No new acceptance or replay is asserted by this migration.

## Verification
cargo test -p butler --test halt_live_baseline_28_2; MAOS_INFERENCE_MODE=replay maos eval halt --class butler
