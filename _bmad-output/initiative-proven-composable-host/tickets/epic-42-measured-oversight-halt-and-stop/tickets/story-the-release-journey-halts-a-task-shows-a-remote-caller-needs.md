---
id: 9
type: story
title: "The release journey halts a task, shows a remote caller needs-input, stops within the published bound and reads both OKRs"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-10]
okrs: [OKR-5, OKR-6, OKR-1]
invariants: [INV-3, INV-4, INV-5, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-journey-test, crates/maos-bin/src/stop_sequence.rs, docs/testing, xtask/src/check_failure_modes.rs]
after: [2, 6, 7, 8, '39.2']
refined: false
hitl: true
risk: medium
---

# The release journey halts a task, shows a remote caller needs-input, stops within the published bound and reads both OKRs

## Description

Closes the epic with the user journey the PRD calls UJ-3: an agent halts, an outside caller sees needs-input and not a timeout, the operator revokes and the stop takes effect within the published bound, and the bundle verifies. It also reads the two OKRs from the committed runs, counts the controls proven by fault injection and checks the kernel ledger.

## Requirements

- **E42-REQ-10a — Halt visible:** WHEN a Spirit raises a halt on a task, an outside A2A caller shall read the needs-input word and not a timeout.
- **E42-REQ-10b — Stop in bound:** WHEN the operator revokes through the door, the stop shall be `effective` within the published bound with no effect after the verdict.
- **E42-REQ-10c — Bundle:** The evidence bundle of the run shall verify offline and carry the halt and stop rows.
- **E42-REQ-10d — OKR-5 reading:** The release record shall state the OKR-5 figure, its interval, its run number and the band it earns, from the committed run.
- **E42-REQ-10e — OKR-6 reading:** The release record shall state the measured P99 beside the declared bound per class and load, and the band the worst class earns.
- **E42-REQ-10f — Table count:** The release record shall state the number of closed controls in the table and that each lists a fault-injection test and a plant.
- **E42-REQ-10g — Kernel ledger:** The release record shall state the epic's measured kernel delta from `xtask kloc-check` and it shall be at most zero.
- **E42-REQ-10h — Claims:** The release record shall carry the claims and boundaries of `contract.yaml` section `claims_and_boundaries`.

## Acceptance from the design

- The halt word and the stop verdict are the ones E39's table and 42.3 define; the journey adds no new word.
- If OD-6 is A the journey counts the smaller table; the page says which.
- The journey does not wait on an open decision beyond those that gate 42.2 and 42.5.

## Invariants & Boundaries

- Binding invariants: `INV-3` (same governance for foreign agents), `INV-4` (verifiable offline), `INV-5` (closed on undecidable), `INV-9` (kernel size)
- Must not change: the verdict words of 42.3, the figures of 42.2 and 42.5, or the frozen fixtures.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-10a | A halt on a task, read by an A2A caller | Needs-input, not a timeout | Journey |
| E42-REQ-10b, E42-REQ-10c | Revoke during the task; export and verify the bundle | `effective` within the bound; zero later effects; bundle verifies with the rows | Journey |
| E42-REQ-10d, E42-REQ-10e | Read the release record | Figures, intervals, bands from the committed runs | Review |
| E42-REQ-10f | `cargo xtask check-failure-modes` | No closed row without a fault test and a plant; count stated | Gate |
| E42-REQ-10g | `xtask kloc-check` | Net at most zero | Gate |
| Planted reds | A halt shown as a timeout; a verdict before the last effect; a missing stop row; a closed control with no fault test; a kernel line added without a removal | Each fails the journey or its gate | Planted red |

Verify: On a clean runner run the journey end to end (passes), read the release record's OKR-5 and OKR-6 lines against the committed runs, and apply each planted red in turn.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#17-slices-and-lanes
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md (UJ-3)

## Notes

- The release journey's remote-caller leg uses E39's A2A face (39.2: a task waiting for the operator); the A2A real case is not required.
- The kernel delta is not measured by this design; the story measures it with the gate at its exit.
- A halt does not call the stop sequence (design section 7); under OD-3 B a pending halt only fences.
