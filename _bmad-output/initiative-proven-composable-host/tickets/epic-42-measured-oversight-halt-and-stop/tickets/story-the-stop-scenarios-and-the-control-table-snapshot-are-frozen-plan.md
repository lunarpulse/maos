---
title: 'Freeze the stop scenarios and the control table snapshot'
type: feature
ticket: '0'
created: '2027-01-01'
status: built
baseline_revision: '773a9f1827b952296cf9efab44ae1850bcb9cf59'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml
  - xtask/frozen-fixtures.toml
  - xtask/src/check_fixture_frozen.rs
  - docs/controls/failure-modes.toml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E42-REQ-01, INV-8, INV-10, OKR-6, OKR-1

**Problem:** The stop sequence (42.4), the harness (42.6) and the control gate (42.8) would be graded against expectations that can still move while they are built.

**Approach:** Two golden fixtures, `stop-bound-v1` and `fault-table-v1`, each with a Python generator as its second reader, registered and frozen before any E42 code, with an `[[epic_order]]` rule for E42.

## Boundaries & Constraints

**Always:** `INV-8` golden sets first: the fixtures are committed before any E42 implementation commit. `INV-10`: no frozen fixture of another epic changes. Scenario ids equal `contract.yaml` `fixture.case_groups.stop_scenarios`, one scenario per group.

**Never:** No production code, no Host behaviour. No latency, duration or budget in `stop-bound-v1`. No edit to `check_fixture_frozen.rs`: the fixture-specific checks live in the generators, which the gate runs as `dual_read`.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| E42-REQ-01a, 01c | Scenario table | 19 contract groups, each with class, triggers, loads, hostile behaviour, observable | `check-fixture-frozen` passes | A missing or extra group fails by name |
| E42-REQ-01b | Latency value | A duration key or value in a scenario | Generator `--check` fails naming the scenario | Planted red |
| E42-REQ-01d | Snapshot | `failure-modes.toml` of the commit that added the manifest | Ids, failure modes, fault-injection counts and expected plant list equal it | A differing count fails by id (planted red) |
| E42-REQ-01e | Edited byte | One byte of a frozen file | Gate fails by name | Planted red |
| E42-REQ-01e | Order | An E42 implementation commit before the freeze | Gate fails naming the commit | Planted red |

**Decisions (operator, 2027-01-01):**
- A restart after a mid-stop Host death kills the recorded survivors before it writes `recovered`; that scenario expects survivors 0. It adds a requirement to 42.4.
- The `no_pidfd` scenario freezes the verdict only; survivors and arrivals are not claimed there.

</frozen-after-approval>

## Code Map

- `xtask/frozen-fixtures.toml` -- register; copy the row and `[[epic_order]]` shape of `task-crash-v1`
- `xtask/src/check_fixture_frozen.rs:1-26` -- draft rows run `complete_against`; frozen rows run `dual_read`; the golden commit is the first `frozen` commit. Not edited.
- `crates/maos-eval/fixtures/task-crash-v1/generate.py` -- pattern for `--check`, `--against-contract`, `manifest.json` (`maos.golden-fixture.v1`), stdlib only
- `contract.yaml` lines 156-170 (harness), 224-236 (fixture), `controls` and `new_rows*` (plant list); its `fault_table: [row_count_8_main_line, all_empty_fault_injection]` is stale
- `docs/controls/failure-modes.toml` -- 46 rows, 25 with an empty list on 6c84279b

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-eval/fixtures/stop-bound-v1/{generate.py,README.md,scenarios.json,manifest.json}` -- the observable definitions, triggers, loads, classes and 19 scenarios; `--check` refuses any duration, `--against-contract` compares the groups
- [x] `crates/maos-eval/fixtures/fault-table-v1/{generate.py,README.md,table.json,manifest.json}` -- snapshot and expected plants; `--check` re-reads the table at the commit that added the manifest (`git log --diff-filter=A`, `git show`)
- [x] `contract.yaml` -- replace the two stale `fault_table` case names
- [x] `xtask/frozen-fixtures.toml` -- both rows, and for E42 one `[[epic_order]]` per golden with subjects `42.1`-`42.9` and path `crates/maos-bin/src/stop_sequence.rs`; draft commit first, freeze commit second

**Acceptance Criteria:**
- E42-REQ-01f: WHEN the story closes, both rows shall be `frozen` and `cargo run -p xtask -- check-fixture-frozen` shall pass from a clean checkout.
- E42-REQ-01e: IF one byte of either fixture changes, THEN the gate shall fail and name the fixture.

## Implementation Notes

- Draft commit 908a80ac, freeze commit 1cbac4cc (register only). Digests: `stop-bound-v1` dc6eddf8…, `fault-table-v1` 5f3f85c1….
- Proven red (edit, run, restore): a latency key in a scenario; a removed scenario; an extra observable; a changed count in `table.json`; one appended byte in `scenarios.json` (gate: `file-changed`, `tree-digest-mismatch`); an empty `feat(pch/42.4)` commit before the freeze (gate: `order-violation` for both goldens).
- The plants of the five OD-6 B rows have no text in the contract; their owning story writes them.

## Plan Change Log

## Review Triage Log

Quick lens, 2027-01-01 (7 findings) and one from the orchestrator's diff read.

| Verdict | Route | Finding and evidence |
| --- | --- | --- |
| false | rejected | Rows are `draft`: the freeze commit is the planned next step, after review. |
| medium | patch | `second_worker_other_token` timed only `door_stop`, so one class lacked two triggers (E42-REQ-06d). Fixed. |
| medium | patch | `no_pidfd` removed both primitives, so a missing pidfd alone was not tested (E42-REQ-04g). Fixed. |
| low | patch | The time refusal missed units such as microseconds (E42-REQ-01b). Fixed, plant red. |
| low | patch | A removed scenario was reported as a byte difference, not by name (E42-REQ-01a). Fixed, plant red. |
| low | patch | Plant texts were not compared with the contract (E42-REQ-01d). Fixed. |
| medium | patch | The snapshot was compared at the manifest commit, not the freeze commit (E42-REQ-01d). Fixed. |
| medium | patch | Scenarios froze observables beyond survivors, arrivals and verdict (E42-REQ-01b); a later need would have forced a new version. Removed. |

## Design Notes

Verdict words come from the design: `effective`, `incomplete` with a reason, `recovered` (boot row). `ambiguous` is a list beside a verdict, not a verdict. `survivors` and `arrivals_after_verdict` are 0 wherever the verdict claims the tree is gone.

## Verification

**Commands:**
- `python3 crates/maos-eval/fixtures/stop-bound-v1/generate.py --check` and the same for `fault-table-v1` -- exit 0
- `cargo run --locked -p xtask -- check-fixture-frozen` -- pass; each plant fails by name
- `cargo test --locked -p xtask` -- pass
