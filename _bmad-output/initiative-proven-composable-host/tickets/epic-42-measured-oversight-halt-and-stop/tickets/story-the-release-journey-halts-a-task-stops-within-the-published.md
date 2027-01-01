---
id: 9
type: story
title: "The release journey halts a task, stops within the published bound, kills a stopped Host's survivors offline and reads both OKRs"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-09]
okrs: [OKR-5, OKR-6, OKR-1]
invariants: [INV-3, INV-4, INV-5, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-journey-test, crates/maos-bin/src/stop_sequence.rs, docs/testing, xtask/src/check_failure_modes.rs]
after: [7, 8, '39.2']
refined: true
hitl: true
risk: medium
---

# The release journey halts a task, stops within the published bound, kills a stopped Host's survivors offline and reads both OKRs

## Description

Closes the epic with the user journey the PRD calls UJ-3, extended with what the review added: an agent halts, an outside caller sees needs-input and not a timeout, the operator stops the Spirit within the published bound, a restart leaves it stopped, and a stopped Host's survivors are killed offline. It reads OKR-6 from the committed run, states that OKR-5 is not published, checks that no control still lacks fault injection, and checks the kernel ledger.

## Requirements

- **E42-REQ-09a — Halt visible:** WHEN a Spirit raises a halt on a task, an outside A2A caller shall read the needs-input word and not a timeout.
- **E42-REQ-09b — Stop in bound:** WHEN the operator stops the Spirit through the door, the verdict shall be `effective` within the published bound with no arrival and no survivor after it.
- **E42-REQ-09c — Restart:** WHEN the Host restarts after the stop, the Spirit shall stay fenced until `quarantine-release`.
- **E42-REQ-09d — Offline:** WHEN the Host is SIGSTOPped, `maosctl stop --offline` shall kill the recorded survivors and skip a reused pid.
- **E42-REQ-09e — Bundle:** The evidence bundle of the run shall verify offline and carry the halt and stop rows.
- **E42-REQ-09f — OKR readings:** The release record shall state that OKR-5 reads `Not published`, and the measured OKR-6 P99 beside the declared bound per class and trigger and the band the worst class earns.
- **E42-REQ-09g — Table:** The release record shall state proven n of m conditions and that `retrofit_pending` is empty.
- **E42-REQ-09h — Kernel ledger:** The release record shall state the epic's measured kernel delta from `xtask kloc-check`, at most zero.
- **E42-REQ-09i — Claims:** The release record shall carry the claims and boundaries of `contract.yaml` section `claims_and_boundaries`.

## Acceptance from the design

- The halt word and the verdict words are E39's table and 42.4's; the journey adds none.
- OD-6 B is decided (2026-12-25): the journey counts the table with the five extra rows.
- The journey waits on no undecided question; all six decisions of the epic are decided (2026-12-25). 42.1 and 42.3 are deferred (operator, 2027-01-01), so the journey does not wait for them.

## Invariants & Boundaries

- Binding invariants: `INV-3` (same governance for foreign agents), `INV-4` (verifiable offline), `INV-5` (closed on undecidable), `INV-9` (kernel size)
- Must not change: the verdict words of 42.4, the figures of 42.6, or the frozen fixtures.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-09a | A halt on a task read by an A2A caller | Needs-input, not a timeout | Journey |
| E42-REQ-09b, E42-REQ-09e | Stop during the task; export and verify the bundle | `effective` in bound; zero later effects and survivors; bundle verifies with the rows | Journey |
| E42-REQ-09c | Restart after the stop | The Spirit stays fenced until release | Journey |
| E42-REQ-09d | SIGSTOP the Host; offline stop | Recorded survivors killed; a reused pid skipped | Journey |
| E42-REQ-09f, E42-REQ-09g | Read the release record | OKR-5 `Not published`; OKR-6 figures and band; n of m; empty retrofit list | Review and gate |
| E42-REQ-09h | `xtask kloc-check` | Net at most zero | Gate |
| Planted reds | A halt shown as a timeout; a verdict before the last effect; a survivor after `effective`; a restart that lifts the stop; an offline stop that kills a reused pid; a missing stop row; a non-empty retrofit list; a kernel line added without a removal | Each fails the journey or its gate | Planted red |

Verify: On a clean runner run the journey end to end (passes), read the release record's OKR-6 line against the committed run and its OKR-5 line, and apply each planted red in turn.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#17-slices-and-lanes
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md (UJ-3)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- The remote-caller leg uses E39's A2A face (39.2); the A2A real case is not required. The offline kill is tested once against a stopped Host and is not timed.
- A halt does not call the stop sequence (design section 7); under OD-3 B a pending halt only adds its fence reason.
