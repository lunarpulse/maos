# E43 task crash baseline (story 43.0)

How today's Host fares when it is killed with directed tasks in flight. This is a record, not a gate: it is
never declared passing, and it says plainly which cases cannot be run on this revision.

Measured 2026-12-25 on a **debug** (dev profile) build of commit 1e29394e plus the uncommitted review changes
(shipped binaries, no `crash-points` feature), three consecutive runs on an AMD Ryzen 9 7950X, Linux 7.3.9-2-cachyos,
rustc 1.100.0. The raw result files are `docs/testing/e43-baseline-raw/run{1,2,3}.json`; the report is
`docs/testing/e43-task-crash-baseline-report.json` (from run 1). An earlier set of three runs, from before the
harness gained its second read, `ledger_at_kill` and the K22 control, is in `docs/testing/e43-baseline-raw-pre-review/`
and agrees with these on everything except where noted. This file claims only what those files show.

## Cases that run on today's code

| Entry | Kill event | Stands in for | Frozen expectation | Observed (runs 1, 2, 3) |
|---|---|---|---|---|
| K07 | accept row readable, acknowledgement already held | after the acknowledgement | `completed`, 1 delivery | run 1: the kill came after the reply row and the task `completed` (1 delivery); runs 2 and 3: accept row only at the kill, `interrupted`, 0 deliveries, still so at the second read ten seconds later |
| K11 / installed_unknown | `TaskAssign` row readable, runner frozen | mid turn | `failed:interrupted_effect_unknown`, 1 delivery | `interrupted`, 1 delivery, still so ten seconds later (3 of 3) |
| K12 / unsafe_class | reply row readable | after the reply row | `failed:interrupted_effect_unknown`, 1 delivery | `completed`, 1 delivery (3 of 3) |
| K20 | accept row readable, two identical keyed asks racing, one retry after the restart | concurrent identical requests across a kill | one task for the key | both racing asks got `DoorUnresponsive` (so both reached the door); one accept row at the kill. Run 1: the retry under the key **created a second task** (ledger: the first id, unlabelled, `interrupted`, 0 deliveries; the second `completed`, 1 delivery): two task records for one key. Runs 2 and 3: the retry got HTTP 500 "operator audit failure ... do not assume a retry is safe", one task, `interrupted`, 0 deliveries |
| K22 / native_only | accept row readable, restart with only the native Spirit | restart with no remaining target | `failed:spirit_unloaded` | `task show` answers 404 `task_not_found` (3 of 3). Control, same cast after the restart: the task shows (200) with state `interrupted` (3 of 3), so the 404 follows from the Spirit leaving the cast, not from the Host. Run 3 also shows a delivery (assignment and reply rows at the kill) |

`interrupted` is how today's Host reads a task it lost track of; the epic says it is never stored and never shown, so
it is an unknown outcome here and not a terminal one.

## Cases that cannot run on today's code

All other 46 entries are reported `not reachable on this revision`. Forty-four need a crash-point hook that no code
declares; the fixture's `crash-boundary-manifest.json` names each point and the story that writes its hook
(43.2, 43.3, 43.4, 43.5, 43.6, 43.8, 43.10, 43.11). Three of those (K09, K11 / native_peer_signal,
K12 / peer_signal_safe) also need the replay-safe list (43.5) and an A2A peer task of the native signal class.
Two (K22 / installed_only, K22 / no_target) need a native Spirit task through the door and a Host started with
an empty cast, neither verified here. Every one of them is graded `not reachable`, never as passed, and a
graded run fails on each. Deliveries on this revision are `TaskAssign` rows
(`host.delivery_count_source = task_assign_rows`); a graded run needs counts taken at the runner.

## Run it

```
cargo test -p maos-bin --test task_crash_baseline_43_0 -- --ignored --nocapture
cargo run -p maos-eval --bin task_crash_eval -- \
    --fixture crates/maos-eval/fixtures/task-crash-v1 \
    --results target/tmp/task-crash-baseline.json \
    --mode baseline --out docs/testing/e43-task-crash-baseline-report.json
```

The test boots several real `maos serve` Hosts in replay mode (no provider call), kills each at its event,
restarts, reads every task back with `maosctl task show` twice (ten seconds apart), and writes
`target/tmp/task-crash-baseline.json` (or `$MAOS_TASK_CRASH_OUT`). It asserts only that each case reached its kill
event; it asserts nothing about what the Host did afterwards.

## Record

| Field | Value |
|---|---|
| Runs | 3, debug build, commit 1e29394e plus the review changes |
| Committed ids per run | 5 in runs 2 and 3, 6 in run 1 (K20's second task) |
| Outcomes | `interrupted` is the commonest (K11 and K20 every run, K07 in 2 of 3), `completed` for K12 every run and K07 in run 1, K22 unreadable |
| Report | `baseline_recorded`, 7 findings, 0 fatal (run 1) |
| Tree digest of the fixture | `4a2ace1df42830c78e2a3528e35632d566e764705937221824650914dfe4d6cd` (evaluator and `check-fixture-frozen --print-digest` agree) |

## What the runs show

* **A duplicate under one scoped key exists today** (K20, run 1): after a kill between the accept row and the key row, a retry with the same key made a second task. In runs 2 and 3 the retry was refused with HTTP 500 and the committed task stayed `interrupted`: unreachable through its key.
* **Acknowledged work is left without a typed outcome**: K07 (acknowledged, accept row only, `interrupted`, never delivered, in 2 of 3 runs, read twice ten seconds apart), K11 (`interrupted` after a delivered turn) and K22 (404 once the Spirit is out of the cast; the same task reads `interrupted` with the Spirit present).
* K12 completes from the reply row: the answer survives, and the frozen set expects a typed failure for an unsafe class.
* The kill by log event is racy (K07 run 1, K22 run 3 killed later than the accept row); the record keeps `rows_at_kill` per case.
* Deliveries here are `TaskAssign` rows, not a runner-side count.
