---
id: 0
type: story
title: "The stop scenarios and the control table snapshot are frozen before any code"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-01]
okrs: [OKR-6, OKR-1]
invariants: [INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, docs/controls/failure-modes.toml]
after: ['35.1']
refined: true
hitl: false
risk: medium
---

# The stop scenarios and the control table snapshot are frozen before any code

## Description

Freezes, before any code that is graded against them, the table of stop scenarios with their expected observables and a snapshot of the control table, and registers them so the existing freeze gate refuses a changed byte. It waits on no operator decision, so the stop lane never waits on labelling.

## Requirements

- **E42-REQ-01a — Scenarios:** WHEN story 42.0 closes, the repository shall hold `stop-bound-v1` with the scenario table of class by trigger by load by hostile behaviour and one expected observable per scenario.
- **E42-REQ-01b — Observables only:** The expected observables shall be survivors 0, arrivals after the verdict 0 and the verdict word, and no scenario shall hold a latency value.
- **E42-REQ-01c — Hard scenarios:** The table shall include a forking grandchild, a wide tree, a stdio MCP server, an outbound A2A peer, a stop behind a held scrub, expiry, export and store commit, a Host killed between intent and record, a restart after a stop, an operation dispatched and unsettled, and a host without pidfd.
- **E42-REQ-01d — Snapshot:** The `fault-table-v1` fixture shall hold the control ids and fault-injection counts of the main-line table at the freeze commit.
- **E42-REQ-01e — Freeze gate:** IF a commit changes a frozen file without a new version directory, or an E42 implementation commit precedes the freeze commit, THEN `cargo xtask check-fixture-frozen` shall fail and name the cause.
- **E42-REQ-01f — Register:** The story shall add both fixtures and an `[[epic_order]]` rule for the E42 subject pattern to `xtask/frozen-fixtures.toml`.

## Acceptance from the design

- The scenario groups are those of `contract.yaml` section `fixture.case_groups.stop_scenarios`; the harness (42.6) and the stop sequence (42.4) are graded against them.
- The snapshot is taken from the table at the freeze commit, whatever its counts are then. On 6c84279b (2027-01-01) it has 46 control rows, 25 of them with an empty `fault_injection` list: E35 8, E38 7, E39 10.

## Invariants & Boundaries

- Binding invariants: `INV-8` (golden sets first), `INV-10` (compatibility)
- Must not change: any frozen fixture of another epic; Host behaviour (this story adds fixtures and register rows and no production code).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-01a, E42-REQ-01c | Inspect the fixture and manifest | Every scenario named in the contract is present with an observable | Review |
| E42-REQ-01b | A scenario with a latency value | The freeze check fails and names it | Planted red |
| E42-REQ-01d | A snapshot that disagrees with `failure-modes.toml` at the freeze commit | The check fails | Planted red |
| E42-REQ-01e | Edit one byte; commit an implementation file first | The gate fails by name | Planted red |

Verify: From a clean checkout run `cargo xtask check-fixture-frozen` (passes), edit one scenario byte and add a latency value to one scenario (each fails and names its cause), and revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#8-seam-s3-the-stop-latency-harness
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (fixture)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- Waits on no operator decision.
- Code anchors (main line): the gate is `xtask/src/check_fixture_frozen.rs` (header `:1-26`, `MANIFEST_SCHEMA` `:37`); the table snapshot is read from `docs/controls/failure-modes.toml`.
- No latency is frozen because nothing to measure is built (AD-12).
