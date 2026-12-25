---
id: 15
type: story
title: "The release journey proves crash recovery, both idempotency claims and all seven control-map legs"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R16]
okrs: [OKR-7, OKR-1]
invariants: [INV-1, INV-4, INV-6, INV-8, INV-9, INV-11]
context: [crates/maos-eval/fixtures/task-crash-v1, RELEASE-HOLDS.md, docs/controls/failure-modes.toml, docs/formal]
after: [14]
refined: true
hitl: true
risk: high
---

# The release journey proves crash recovery, both idempotency claims and all seven control-map legs

## Description

Verification only; it builds no feature. On the integrated release tree it runs the frozen crash suite at every declared boundary including rotation, the trace check, the model and its mutants, the erasure, restore and policy cases, and records the kernel ledger. It re-runs all seven control-map legs `claim.hole1` to `claim.hole7` and fails on a missing or failed leg, keeping hole 3's configuration qualifier. It checks that the report of story 43.14 verifies offline, grades the operator-approved bands without any external exactly-once claim, and states separately what E43 closed (holes 6 and 7) and what the initiative's OKR-1 band reads.

## Requirements

- **R16 (43.15; OKR-7, OKR-1):** When the release journey runs, it shall grade the frozen suite at every declared boundary, re-run all seven control-map legs, verify the model, trace and policy gates and the report, and record the kernel ledger.

## Acceptance from the design

- **Frozen suite, all 51 entries.** The full `task_crash_eval --mode grade` runs over a result file produced on the release tree by the `crash-points` build, with the register's tree digest (`--expect-tree-sha256`, the frozen `task-crash-v1` row), a source root and an evidence directory. It reports a non-empty denominator, committed ids equal to the ids with exactly one permitted outcome, zero duplicates under OD-2 B, no acknowledged id missing from the ledger, every declared point reached (`boundaries_not_reachable` empty) and the bands the rulings make reachable.
- **Bands.** Passable (every committed id has one permitted outcome, zero duplicates, non-empty denominator); Good (the safe class `native.mira.peer_signal` re-run and completed after a crash, every other interrupted task failed with a typed reason); Excellent (Good at every declared boundary, with the ordering model checked and the trace checked against it). The report grades only what OD-1 B and OD-2 B make reachable and states no exactly-once claim for external effects.
- **Trace and model.** `check-trace` accepts every run of the suite; the pinned offline TLC command passes every invariant and each of the fifteen mutants produces a counterexample.
- **Policy, erasure, restore.** The policy gate cases of 43.12 and 43.13, the erasure cases (K24 to K28, K38) and the restore cases (K29 to K31, K37, K39) are part of the run and each is reported.
- **Control map.** `maos verify --offline` re-runs all seven legs (`claim.hole1.outbound` to `claim.hole7.a2a_message_id`); the journey fails on a missing or failed leg; hole 3 keeps its qualifier (closed with `budget_refusal = refuse` witnessed, the v1.2.0 default `warn` recorded as a boundary).
- **Report.** The report built by 43.14 verifies offline with `verify-release.py`; the journey fails if it does not.
- **Kernel ledger.** The epic's net `maos-kernel-core` tokei delta is zero or below against the pre-epic baseline, per story and in total; the ledger is recorded in the report.
- **Shipped binary.** The shipped binary contains no crash-point symbol; the journey fails if it does.
- **Statements.** The final report says E43 closed holes 6 and 7, and separately what the initiative's OKR-1 and OKR-7 bands read on the tree; it records the limits (halt durability is E42's, no third-party effect is claimed exactly once, paired restore undetectable).

## Crash hooks and frozen cases

This story declares no hook. It runs every point of the manifest (`crash-boundary-manifest.json`, 39 points) on the release tree, and the evaluator fails if any declared point has no case or was not reached. The frozen cases K01 to K41 (51 entries) are all graded here by the full evaluator, after each owner story has turned its own cases green: stories 43.2 to 43.11 as listed in their files (K01, K02, K07, K20, K23 in 43.3; K03 to K06, K19, K40 in 43.4; K41 in 43.5; K14 to K17 and K36 in 43.6; K08 to K13, K18, K21, K22, K32 to K35 in 43.8; K24 to K28 and K38 in 43.10; K29 to K31, K37 and K39 in 43.11).

## Invariants & Boundaries

- Binding invariants: `INV-1` (kernel invariants hold (I2, log before deliver)), `INV-4` (verifiable offline), `INV-6` (no gaps in implementation), `INV-8` (golden sets first), `INV-9` (kernel envelope), `INV-11` (payloads out of the signed log)
- Must not change: Everything: this story edits no production code; a failure it finds is fixed in the owner story, not here.
- Must not change: The frozen fixture and its register row: a correction would be `task-crash-v2` and a regrade.
- Must not change: The operator's bands: no band is graded above what the rulings make reachable.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R16 (grade) | `task_crash_eval --mode grade` over the release-tree result file with the register digest, source root and evidence directory | Verdict pass; denominator non-empty; committed ids equal permitted-outcome ids; zero duplicates; `boundaries_not_reachable` empty | Journey run. Planted red: delete one case from the result file: the evaluator fails by name |
| Req R16 (missing hook) | Remove one declared hook from the source (a crash-point case with no hook) | The graded run fails `not reachable on this revision` | Planted edit, restored. Planted red is the check itself |
| Req R16 (symbol in binary) | Build the shipped binary with a planted crash-point symbol | The journey fails | Planted edit. Planted red is the check itself |
| Req R16 (model and trace) | Run the pinned TLC command, the mutants and `check-trace` over every suite trace | All invariants hold; fifteen counterexamples; every trace accepted | Journey step. Planted red: reverse one event pair in a trace: `check-trace` fails |
| Req R16 (control map) | `maos verify --offline` with a planted failing hole leg; with a missing hole leg | The journey fails naming the leg | Planted edits. Planted red is the check itself |
| Req R16 (hole 3 qualifier) | Run with `budget_refusal = warn` | Hole 3 reads with its qualifier recorded as a boundary, not as a plain pass | Journey assertion. Planted red: drop the qualifier: the assertion fails |
| Req R16 (report) | Verify the 43.14 report offline; change one byte | Verifies; fails after the change | Journey step. Planted red is the check itself |
| Req R16 (kernel ledger) | `cargo xtask kloc-check` and `check-kernel-baseline` against the pre-epic baseline | Non-positive epic delta | Gate runs. Planted red: add a line to a kernel file: the ledger shows a positive delta and the journey fails |
| Req R16 (statements) | Read the report's closing statements | E43's two holes, the OKR-1 and OKR-7 band readings stated separately, no exactly-once external-effect claim | Text test. Planted red: add an exactly-once sentence: the text test fails |

Verify: Run the release journey on the integrated tree and see the full frozen suite graded with a non-empty denominator, committed ids equal to ids with one permitted outcome, zero duplicates and every declared point reached; see the model, its fifteen mutants and the trace check pass; see all seven control-map legs re-run; see the 43.14 report verify offline; plant a missing case, a missing hole leg and a crash-point symbol in the shipped binary and see each fail the journey.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-eval/src/bin/task_crash_eval.rs:4-22` the CLI (`--mode grade`, `--expect-tree-sha256`, `--source-root`, `--evidence-dir`), `crates/maos-eval/src/task_crash/evaluate.rs:174` `hooks_declared_in`, `:253-308` the integrity checks (tree digest, source root, evidence), `crates/maos-eval/fixtures/task-crash-v1/` and `xtask/frozen-fixtures.toml` (the `task-crash-v1` row, `state = "frozen"`, and its digest).
- `crates/maos-bin/src/verify_exercises.rs:50` `SPECS` (after 43.9: 20 legs, seven claim legs) and `crates/maos-bin/src/verify.rs`: the control-map legs; `crates/maos-bin/tests/claims_hold_35.rs` and `crates/maos-journey-test/tests/` (the journey harness: `host.rs` `Host`, `claims_hold_35.rs` pattern): new journey test `crates/maos-journey-test/tests/task_durability_43.rs` (builder's name).
- `docs/formal/` (model, mutants), `xtask/src/check_trace.rs` (43.1), `xtask/src/kloc_check.rs` and `xtask/src/main.rs:460` `check-kernel-baseline`, `.github/workflows/discipline.yml` (a job for the journey and its place in `aggregate` and `release-ready` like `evidence-clean-room` at `:3501`).
- The 43.14 report and `packaging/verify-release.py`; `RELEASE-HOLDS.md` (the final rows); `docs/controls/failure-modes.toml` (all thirteen `task_*` and `operator_policy_analysis` rows `closed`).

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#14-release-journey-4315
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (release, measurement)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md (OKR-1, OKR-7)

## Notes

- Grades existing artifacts only; the report producer is 43.14.
- Contradiction, proposed ruling (Sofia, 2026-12-25): the evaluator's graded mode needs `--expect-tree-sha256`, which is the register's `tree_sha256` for `task-crash-v1` (the row reads `state = "frozen"` in this tree; the story reads the digest and never edits the row). The story's human gate (`hitl`) is the operator's acceptance of the graded report.
- Proposed ruling: the full graded run is the only place all 51 cases are run together; each owner story turns its own cases green by its own tests (grading rule in each story). A failure here is a defect in the owner story and is fixed there; this story only records it.
- Limit stated, not closed: no claim of exactly-once for any outside effect; a halt held only in memory is lost across a kill (E42); the paired restore is undetectable; the policy gate proves only the encoded schema and properties. The report and the final claim rows say so.
- Grades existing artifacts only; the report producer is 43.14.
