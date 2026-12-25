---
id: 8
type: story
title: "Every closed control in the table lists a fault-injection test and a plant that makes it fail"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-09]
okrs: [OKR-1]
invariants: [INV-5, INV-8]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, xtask/src/check_failure_modes.rs, docs/controls/failure-modes.toml, crates/maos-pdp/tests/deny_fault_inject.rs, crates/maos-secrets/tests/kms_fault_inject.rs, .github/workflows]
after: [0, 3]
refined: false
hitl: false
risk: high
---

# Every closed control in the table lists a fault-injection test and a plant that makes it fail

## Description

Makes the epic's Done-when sentence checkable: every closed control row names at least one fault-injection test, and a plant file per row proves that test can fail. Today the table's gate checks that a listed test exists and never that any is listed; on the main line none of the 8 rows lists one.

## Requirements

- **E42-REQ-09a — Empty list:** IF a `closed` control row has an empty `fault_injection`, THEN `xtask check-failure-modes` shall fail with `fault-injection-empty` naming the row.
- **E42-REQ-09b — Plant file:** IF a row has no `docs/controls/plants/<id>.diff`, THEN the check shall fail with `fault-plant-missing`.
- **E42-REQ-09c — Plant applies:** IF a plant does not pass `git apply --check` on the tree, or touches no file that carries the row's `// maos-control: <id>` marker, THEN the check shall fail with `plant-not-applicable`.
- **E42-REQ-09d — Nightly proof:** A nightly job shall apply each plant to a scratch checkout, run only that row's `fault_injection` tests and require at least one failure.
- **E42-REQ-09e — Retrofit:** The story shall give every closed row of the table at its start a fault-injection test that makes the row's undecidable condition true and asserts the guarded action did not happen and a typed refusal appeared.
- **E42-REQ-09f — New rows:** The story shall add the control row `halt` (closed) with its test and plant.
- **E42-REQ-09g — Counted:** The story shall record the row count at its start and the count at its exit in `contract.yaml` section `fault_injection` and in the story.
- **E42-REQ-09h — Extra rows:** WHERE the operator rules OD-6 B, the story shall add closed rows `pdp`, `approval_hold`, `log_write`, `kms` and `consent`, each with a closed-failure statement, a test and a plant.

## Acceptance from the design

- The rows `stop_sequence` (42.3) and `inflight_cancel` (42.4) arrive with their own tests and plants and are included in the count.
- The gate stays static: it never runs a test (`xtask/src/check_failure_modes.rs` header); the nightly job runs the plants.
- PDP and KMS already have fault-injection tests outside the table (`crates/maos-pdp/tests/deny_fault_inject.rs`, `crates/maos-secrets/tests/kms_fault_inject.rs`); the new rows reference them where they meet the rule of E42-REQ-09e.
- A control added by a later epic is proven by that epic (AD-11); the release journey counts the table again.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-8` (golden sets first)
- Must not change: any control's failure mode or code (this story adds tests, plants, rows and gate rules); the `witness` row's recorded exception (E37).
- Must not change: the rule that the gate runs no test.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-09a | A closed row with an empty list | `fault-injection-empty` names the row | Planted red |
| E42-REQ-09b, E42-REQ-09c | A row with no plant; a plant that does not apply; a plant touching no marker file | The matching finding | Planted red |
| E42-REQ-09d | The nightly run over every plant | Each plant turns at least one listed test red | Nightly job |
| E42-REQ-09e, E42-REQ-09g | The table at exit | No closed row with an empty list; counts recorded | `cargo xtask check-failure-modes` |
| E42-REQ-09f | The `halt` row | Test and plant present; NaN case refuses and logs | Fault test |
| E42-REQ-09h | The five rows (OD-6 B) | Each closed with a test and a plant | `cargo xtask check-failure-modes` |

Verify: Run `cargo xtask check-failure-modes` (passes), empty one row's list, delete one plant and corrupt one plant in turn (each fails by name), and read the nightly job's per-row result.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#12-seam-f1-every-control-proven-by-fault-injection
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (fault_injection, controls)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-11)

## Notes

- The five extra rows wait on OD-6 (open); the gate and the retrofit do not. The plan checkpoint splits the five rows into a second story if the retrofit alone is more than one agent's work.
- Counts read 2026-12-25: main line 8 control rows, 0 with fault injection (`docs/controls/failure-modes.toml` lines 54, 96, 108, 148, 173, 185, 219, 262); evidence worktree 11 rows, 3 with; task-store worktree 14 rows, 6 with. AD-11 names fifteen families; seven have no row anywhere (PDP, approval hold, halt, stop, log write, KMS, consent).
- The checker today: a listed test must exist, be a test function and not be ignored (`xtask/src/check_failure_modes.rs:478-500`); `fault_injection` may be empty (`:75`, `:666-668`).
