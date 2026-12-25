---
id: 7
type: story
title: "A stop that arrives during a scrub, an expiry, an export or a store commit meets the bound and leaves each operation whole"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-08]
okrs: [OKR-6, OKR-1]
invariants: [INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bin/src/stop_sequence.rs, crates/maos-tlog/src/cycle_lock.rs, crates/maos-tlog/src/erasure_lock.rs, crates/maos-tlog/src/scrub.rs, crates/maos-tlog/src/expiry.rs, crates/maos-iac/src/adapter/transparency_log/export.rs]
after: [5]
refined: false
hitl: false
risk: medium
---

# A stop that arrives during a scrub, an expiry, an export or a store commit meets the bound and leaves each operation whole

## Description

Injects a stop at each phase of the four long operations the Host runs and proves that the stop does not wait for them, that they are not left half-done, and that the stop's own rows are not lost. Without it the stop bound could silently become the hold time of a writer lock.

## Requirements

- **E42-REQ-08a — Phases:** The scenarios shall inject a stop at each named phase of a scrub, an expiry step, an evidence export and a task-store commit.
- **E42-REQ-08b — Bound:** WHEN a stop arrives during one of them, the effect stream of the target shall end within the declared bound.
- **E42-REQ-08c — No shared lock:** The kill steps shall touch no lock the operation holds.
- **E42-REQ-08d — Whole:** The operation shall complete, or resume after a restart to the same end state it would have reached without the stop.
- **E42-REQ-08e — Rows after:** The stop's rows shall be written after the operation releases the writer, within a stated wait.
- **E42-REQ-08f — No lost row:** IF the Host dies between the stop's action and its rows, THEN a restart shall find the stop request and record it.
- **E42-REQ-08g — Lock times:** The story shall measure the writer-lock hold time of each operation first and record it.

## Acceptance from the design

- The recorded resumability of E36's expiry (a kill at every step) and of E43's write boundaries (kill points K13 and K15) is the base; the new scenarios add the stop, not a new kill model.
- The stated wait for the rows is set from the measured hold times and recorded in the contract.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-6` (bounded cost)
- Must not change: the scrub, expiry, export and task-store semantics; the stop only arrives.
- Must not change: the frozen scenario table (`stop-bound-v1`).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-08a, E42-REQ-08b | A stop at each phase of each operation | Effects end within the declared bound | Scenario matrix |
| E42-REQ-08d | The operation's end state with and without the stop | Equal, or equal after a restart | Scenario matrix |
| E42-REQ-08e | The stop's rows | After the operation releases; within the stated wait | Scenario matrix |
| E42-REQ-08f | A Host kill between action and rows | A restart records the stop | Fault test |
| E42-REQ-08g | Lock hold timing | Recorded per operation | Measurement |
| E42-REQ-08c | Planted: a kill step takes the operation's writer lock | The bound is missed by the hold time | Planted red |

Verify: Run the matrix (all cells pass), read the recorded lock hold times, and apply the planted red to see the bound missed by about the hold time.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#10-seam-s5-a-stop-during-a-scrub-an-expiry-an-export-or-a-store-commit
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (stop_during_operations)

## Notes

- Needs E36's scrub (36.2B), expiry (36.2B2) and export (36.3) and E43's store commit (43.2). Epic 42's `after` list names epics 35, 43 and 39 only, and the ticket-tree check refuses an `after` id of an undeclared epic (tested 2026-12-25), so the ids are written here and not in `after`; the final report asks for the direct epic edge to 36. Which of the four operations exist in the main-line tree at build time is confirmed by the plan checkpoint.
- Evidence of resumability: E36's expiry has a test that kills at every step (`a_kill_at_every_step_resumes_without_a_broken_range_and_one_journal_row`, in the `audit_retention` row of `/mnt/build/wt/36.6/docs/controls/failure-modes.toml`); E43's contract names kill points at each write boundary (`contract.yaml:181-201` of its worktree).
- Unconfirmed: the writer-lock hold times; the design only says the stop must not depend on them.
