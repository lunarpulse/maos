---
id: 8
type: story
title: "Every closed control lists one fault-injection test per condition and a plant that makes it fail"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-08]
okrs: [OKR-1]
invariants: [INV-5, INV-8]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, xtask/src/check_failure_modes.rs, docs/controls/failure-modes.toml, crates/maos-pdp/tests/deny_fault_inject.rs, crates/maos-secrets/tests/kms_fault_inject.rs, .github/workflows]
after: [0, 4]
refined: true
hitl: false
risk: high
---

# Every closed control lists one fault-injection test per condition and a plant that makes it fail

## Description

Makes the epic's Done-when sentence checkable: every closed control names a fault-injection test for each condition under which it cannot decide, and a plant file proves each test can fail. Today the gate checks that a listed test exists and never that any is listed; on the main line 25 of the 46 rows list none.

## Requirements

- **E42-REQ-08a — Empty list:** IF a `closed` row has an empty `fault_injection`, THEN `xtask check-failure-modes` shall fail with `fault-injection-empty` naming the row, unless the row is in the counted `retrofit_pending` list.
- **E42-REQ-08b — Conditions:** The `undecidable` field shall become a list of conditions, and IF a condition has no fault-injection test, THEN the check shall fail with `condition-untested`.
- **E42-REQ-08c — Plant:** IF a row has no `docs/controls/plants/<id>.diff`, or the plant does not pass `git apply --check`, or it touches no file with the row's `// maos-control: <id>` marker, THEN the check shall fail with `fault-plant-missing` or `plant-not-applicable`.
- **E42-REQ-08d — Proof:** A nightly job shall apply every plant to a scratch checkout and run only that row's tests, and CI shall do so for any row whose marker file a change touches; each plant shall turn at least one listed test red.
- **E42-REQ-08e — Published count:** The page shall publish proven n of m conditions, the default state of each switch (a row behind a switch is proven with it on and the page says which rows default off) and the open hole rows.
- **E42-REQ-08f — Own rows:** The story shall add the rows `halt`, `stop_sequence` and `inflight_cancel`, each with its conditions, tests and plant.
- **E42-REQ-08g — Retrofit list:** The story shall add `retrofit_pending` to the xtask register naming every row whose list is empty at inception, and the gate shall pass with it.
- **E42-REQ-08j — E35's rows:** The story shall prove the eight rows of E35 (`outbound_policy`, `budget_spend_guard`, `door_authentication`, `remote_operator_door`, `installed_publisher_pin`, `a2a_pin_store`, `launch_preflight`, `upgrade_report`), each with its conditions, tests and a plant, and take them off the list.
- **E42-REQ-08h — Counted:** The story shall record the row count at its start and at its exit in `contract.yaml` section `fault_injection` and in the story.
- **E42-REQ-08i — Extra rows:** The story shall (OD-6 B, decided by the operator, 2026-12-25) add closed rows `pdp`, `approval_hold`, `log_write`, `kms` and `consent`, each with a closed-failure statement, conditions, tests and a plant.

## Acceptance from the design

- A test counts when it makes the condition true and asserts the guarded action did not happen and a typed refusal appeared.
- PDP and KMS already have fault tests outside the table (`crates/maos-pdp/tests/deny_fault_inject.rs`, `crates/maos-secrets/tests/kms_fault_inject.rs`); the new rows reference them where they meet that rule.
- The owner of an empty row proves it: this epic the eight of E35, which was accepted without them; E38 its seven and E39 its ten (operator, 2027-01-01). The release journey (42.9) requires `retrofit_pending` empty. A control added by a later epic is proven by that epic (AD-11).

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-8` (golden sets first)
- Must not change: any control's failure mode or code; the `witness` row's recorded exception (E37); the rule that the gate itself runs no test.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-08a | A closed row with an empty list, not in the pending list | `fault-injection-empty` names the row | Planted red |
| E42-REQ-08b | A row whose `undecidable` is free text; a condition with no test | `conditions-missing`; `condition-untested` | Planted red |
| E42-REQ-08c | No plant; a plant that does not apply; a plant touching no marker file | The matching finding | Planted red |
| E42-REQ-08d | The nightly run over every plant | Each plant turns at least one listed test red | Nightly job |
| E42-REQ-08e, E42-REQ-08h | The page and the record | n of m, switch defaults, open holes; counts at start and exit | Review |
| E42-REQ-08f, E42-REQ-08i, E42-REQ-08j | The own rows, the five under OD-6 B and E35's eight | Tests and plants present; closed failure stated | `cargo xtask check-failure-modes` |

Verify: Run `cargo xtask check-failure-modes` (passes), then empty one row's list, delete one plant and corrupt one plant in turn (each fails by name), and read the nightly job's per-row result and the page's n of m.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#12-seam-f1-every-control-proven-by-fault-injection
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (fault_injection, controls)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-11)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- Decided by the operator, 2026-12-25: OD-6 B, so the five extra rows are in scope. The plan checkpoint splits the five rows and E35's eight into a second story if the gate alone is more than one agent's work.
- Counts read 2027-01-01 on 6c84279b: 46 control rows, 21 with fault injection and 25 without (E35 8, E38 7, E39 10); all 7 holes closed. Re-count at the start of the story. AD-11 names fifteen families.
- The checker today: a listed test must exist, be a test function and not be ignored (`xtask/src/check_failure_modes.rs:478-500`); an empty list is accepted (`:75`, `:666-668`); `undecidable` is free text and one row can hold several conditions (`failure-modes.toml:63`, `:194`).
