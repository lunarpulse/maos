# Ask of Epic 35 (for the E35 owner), from Epic 42 design v1.1.0

> Settled, 2027-01-01: story 42.8 proves the eight rows of Epic 35 itself (operator).

Written text only; no E35 file is edited by E42's design. Source of the need: review finding 9 of FableAnchor. Counted 2026-12-25 in `docs/controls/failure-modes.toml` on the main line: **8 control rows, all with `fault_injection = []`** (lines 54, 96, 108, 148, 173, 185, 219, 262). The gate `xtask check-failure-modes` accepts an empty list and runs no test (`xtask/src/check_failure_modes.rs:75`, `:478-500`, `:666-668`).

## What E42 needs from E35

The eight rows are E35's: `outbound_policy`, `budget_spend_guard`, `door_authentication`, `remote_operator_door`, `installed_publisher_pin`, `a2a_pin_store`, `launch_preflight`, `upgrade_report`. For each, in E35's own tests and rows:

1. Split `undecidable` (one free-text field, several conditions in a row, for example `failure-modes.toml:63`) into a list of conditions.
2. List one fault-injection test per condition: a test that makes the condition true and asserts the guarded action did not happen and a typed refusal appeared. Existing tests in `tests` that already do this move to `fault_injection`.
3. Where the row is behind a switch (for example `outbound_private`, `failure-modes.toml:19-30` area), say which state the test runs in.

## How E42 carries it

Story 42.8 lands the gate with a counted `retrofit_pending` list that holds these eight rows at inception, so the gate passes today. The release journey (42.9) requires the list **empty**. If E35 cannot do the retrofit, the rows stay in the list, the journey does not pass, and the operator decides whether E42 does it.

## Not asked

No change to any control's failure mode or code.
