---
id: 8
type: story
title: "A restart gives every acknowledged task an outcome, whatever runners exist"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R9]
okrs: [OKR-7]
invariants: [INV-2, INV-5, INV-7]
context: [crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/main.rs, crates/maos-bin/src/assertion_supply.rs, crates/maos-eval/fixtures/task-crash-v1, docs/formal]
after: [7]
refined: true
hitl: true
risk: high
---

# A restart gives every acknowledged task an outcome, whatever runners exist

## Description

Gives every acknowledged task an outcome after a restart, whatever runners are configured. Recovery is two passes, once per boot. Pass 1 runs after the store opens, with no runner registered and before intake: it extends the boot reconciliation of 43.4, fails any `requires_assertion` task `assertion_not_replayable` before any recovered dispatch, classifies each running task from its latest attempt's store `dispatch_possible` and persisted class (an unmarked attempt is abandoned and a new one queued; a marked one is re-run only if the pure gate allows, else it fails `interrupted_effect_unknown` or `retry_exhausted`), and rechecks authorisation, quarantine, budget, approvals and halt before a retry. Pass 2 runs once at the end of boot composition and fails every still-queued task whose Spirit has no runner as `spirit_unloaded`. Recovery never produces `completed` or `halted`. This story replaces 43.3's interim boot rule and grades the thirteen cases that depend on it.

## Requirements

- **R9 (43.8; OKR-7, AD-9):** When the Host starts, recovery shall run once, with no runner required, writing missing rows, failing any task that needed an assertion, classifying each non-terminal task from its store dispatch marker and class, and failing every task whose target no longer exists, so no acknowledged task stays non-terminal.

## Acceptance from the design

- **Pass 1 (no runner, before intake).** In order: (a) missing acceptance rows and markers (43.4); (b) missing terminal rows; (c) pending claim retirement; (d) every non-terminal task with `requires_assertion` fails `assertion_not_replayable` (through `fail_unstarted` when no attempt is active, else `terminalize`) before any dispatch, the first included; (e) each `running` task is classified from its latest attempt: `dispatch_possible = 0` marks the attempt abandoned and leaves the task `accepted` for a new attempt, whatever the class; `dispatch_possible = 1` re-runs only if the gate of 43.5 allows (class declared `side_effect_free` or `effect_keyed`, listed by the operator, marked dispatches below `max_dispatches`), otherwise fails `interrupted_effect_unknown` (limit reached: `retry_exhausted`); (f) the old-binary scan of 43.3 (`legacy_writer_detected`).
- **Store only.** Recovery reads the store and never the log to decide whether a dispatch may have happened, so a task killed after its reply row was journaled and before its terminal commit fails `interrupted_effect_unknown` like any other possibly dispatched unsafe task; a log restored alone or an expired segment changes no decision.
- **Pass 2 (`boot_complete`).** Called once at the end of boot composition, after the last `register`, whether zero, one or many runners were configured: every still-`accepted` task whose Spirit has no runner fails `spirit_unloaded` through `fail_unstarted`.
- **Never completes.** Recovery may re-run or fail a task; it never produces `completed` or `halted` from reconstructed evidence, because the answer and the halt are durable only through the terminal commit.
- **Retry rechecks.** A re-run passes through the normal paths for authorisation, quarantine, budget, approvals and halt state and never reuses a stored assertion; a signal re-run is given no inference port.
- **Order and idempotence.** Tasks are handled in acceptance order within the existing quotas; running recovery twice, or killing it inside itself, changes nothing the second time.
- **Interim rule gone.** 43.3's rule (requeue accepted, fail running) is deleted; no code path other than recovery decides a running task's fate at boot.
- **Trace completeness.** Every write added by 43.2 to 43.7 has its trace emitter and its row in the transition-to-code map; this story checks that and adds any that is missing; `check-trace` accepts every suite run.
- **Rows.** `task_recovery` (fault test `task_recovery::no_runner_still_terminalizes`) and `task_assertion_gate` (`task_recovery::requires_assertion_never_dispatches`), both `closed`.

- **Halt resolution repair, report, reasons (E39 ask).** Pass 1 repairs a missing halt resolution from the `halt.resolve` decision row by halt id (an expired decision row cannot be repaired and is disclosed) and appends the `halt_resolved` row; it returns a `RecoveryReport` and sets `recovery_state()` (`Booting`, `Pass1Done`, `BootComplete`) so a face refuses to bind while `Booting`. `interrupted_after_reply` joins the task store's `FAILURE_REASONS`, giving the contract's 22; a parity test reads the contract list and fails on a difference in either direction (planted red: a word added to one side only).

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.8): `recovery.mid_pass` (kill, after the first task of recovery pass 1 is handled and before the second). The points `boot.no_runner` (restart: the harness changes the cast) and `recovery.requires_assertion` (restart: recovery meets a task with `requires_assertion`) need no source hook. The setup point `accept.after_marker` (43.4) is used by K22 and K35.

Frozen cases this story turns green: **K08** (`completed`, 1), **K09** (`completed`, 1; the inference port never called), **K10** (`failed:interrupted_effect_unknown`, 0), **K11** `installed_unknown` (`failed:interrupted_effect_unknown`, 1) and `native_peer_signal` (`completed`, 2), **K12** `peer_signal_safe` (`completed`, 2) and `unsafe_class` (`failed:interrupted_effect_unknown`, 1), **K13** (`failed:interrupted_effect_unknown`, 1; never `completed`), **K18** (three tasks, `completed`, `completed`, `failed:interrupted_effect_unknown`), **K21** (`failed:retry_exhausted`, 1), **K22** `installed_only`, `native_only`, `no_target` (each `failed:spirit_unloaded`, 0), **K32** (`completed`, 2), **K33** (`failed:interrupted_effect_unknown`, 1, across segment expiry), **K34** `late_wire_reply` and `stale_store_proposal` (`completed`, 2) and **K35** (`failed:assertion_not_replayable`, 0). The cases that need the safe list run with the list `native.mira.peer_signal` from `safe-classes.json`; the default list is empty.

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-2` (no new outbound path), `INV-5` (fail closed), `INV-7` (no drift from the objectives)
- Must not change: Callers: an answer or halt a caller already saw is never changed by recovery; a task that was terminal stays so.
- Must not change: Authority: recovery never changes the acting principal and never replays an assertion.
- Must not change: The default list of replay-safe classes stays empty; the frozen safe-class list is used only by the cases that name it.
- Must not change: The frozen fixture, the evaluator and the kernel (`maos-kernel-core` gains no tokei line).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R9 (K08, K32) | Kill after `begin_attempt` and before the marker (K08); a second attempt begun but never marked (K32) | The attempt is abandoned and a new attempt runs; `completed`; deliveries 1 and 2 | Graded `k08_*`, `k32_*`. Planted red: treat an unmarked attempt as dispatched: the task fails and the test fails |
| Req R9 (K09, K10, K11) | Kill after the marker for a native signal task (K09), for an installed task (K10), and mid turn for both classes (K11) | Signal: re-run once under a new attempt with no inference port, `completed`; installed: `failed:interrupted_effect_unknown`, no delivery | Graded `k09_*`, `k10_*`, `k11_*`. Planted red: call the inference port on the re-run: the failing port is called and the test fails |
| Req R9 (K12, K13) | Kill after the reply row, signal and unsafe variants; K13: reply and halt in memory then kill (operator turn) | Signal re-runs and completes; unsafe and K13 fail `interrupted_effect_unknown`; none restarts as `completed` from the reply row | Graded `k12_*`, `k13_*`. Planted red (mutant `recovery_completes_from_reply_row`): complete from the reply row: K13 reads `completed` and the test fails |
| Req R9 (K21) | Two marked dispatches then a crash | `failed:retry_exhausted` | Graded `k21_*`. Planted red: raise the limit: a third dispatch occurs and the test fails |
| Req R9 (K22 no runner) | Setup kill at `accept.after_marker`; restart with an installed-only, a native-only and a no-target cast | Each task `failed:spirit_unloaded`, 0 deliveries, none left queued | Graded `k22_*` (three variants). Planted red (mutant `recovery_skipped_without_runner`): skip pass 2: a task stays non-terminal and the test fails |
| Req R9 (K35 assertion) | A task with `requires_assertion` set, killed at `accept.after_marker` | `failed:assertion_not_replayable` before any dispatch, 0 deliveries | Graded `k35_*`. Planted red (mutant `recovered_dispatch_without_assertion_check`): dispatch first: a delivery is counted and the test fails |
| Req R9 (K33 expiry) | Mark an installed dispatch, expire the segment holding the assignment row, restart | `failed:interrupted_effect_unknown`; never retried | Graded `k33_*`. Planted red: read dispatch from the log: the decision flips and the test fails |
| Req R9 (K34 stale) | Late wire reply and stale store proposal naming attempt 1 while attempt 2 runs | Both refused; the one terminal outcome is attempt 2's `completed` | Graded `k34_*`. Planted red: let attempt 1 finish: two outcomes and the test fails |
| Req R9 (K18) | Kill inside recovery; recover twice more | Each task one outcome; the second and third recoveries change nothing | Graded `k18_*` with `recovery.mid_pass`. Planted red: make a recovery step non-idempotent: a duplicate delivery or row appears and the test fails |
| Req R9 (all acknowledged tasks) | After each restart variant, list every acknowledged task | None is non-terminal | Suite assertion. Planted red: drop pass 2: a queued task remains and the assertion fails |
| Req R9 (trace) | `cargo xtask check-trace` over each suite run's trace | Every run accepted; the map has a row for every write of 43.2 to 43.7 | Gate run and map check. Planted red: delete one map row: the check fails |
| Controls | `cargo xtask check-failure-modes` | `task_recovery` and `task_assertion_gate` `closed` with existing tests | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the graded `task_crash` tests K08 to K13, K18, K21, K22, K32, K33, K34 and K35 and see each reach its permitted outcome by ledger id: the signal task re-run once with its inference port never called, installed tasks failed `interrupted_effect_unknown`, no task completed from a reply row, and no acknowledged task non-terminal after an installed-only, native-only or no-target restart; run recovery twice and kill it inside itself and see nothing change.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/main.rs:5279` and `:7368` the two `DirectedTasks::new` sites and the single boot point of 43.3: pass 1 runs there before intake, pass 2 (`boot_complete`) at the end of boot composition after `register` at `crates/maos-bin/src/directed_task.rs:518`.
- `crates/maos-bin/src/directed_task.rs:1012` `pump`, `:1040-1043` `end_unstarted(spirit_unloaded | spirit_quarantined)` (becomes `fail_unstarted`), `:1128` `finish`; `crates/maos-bin/src/assertion_supply.rs:3-8` and `:62-75` (a task without an assertion ran under the environment identity on its first run, so recovery does not change who acts).
- `crates/maos-task-store` (`attempt.dispatch_possible`, `current_attempt`, `class_id`, `requires_assertion`) and the pure gate of story 43.5; the append-once reconciliation of 43.4; the legacy scan of 43.3.
- `crates/maos-bin/src/native_task.rs:299` `MiraRunner` and `spirits/mira/src/task.rs:395` `handle_task`: the re-run without an inference port; `crates/maos-bin/src/installed_spirits.rs:497` `run_turn`.
- `crates/maos-eval/fixtures/task-crash-v1/cases.json` (the 13 case groups above; `safe-classes.json` for the list the retry cases use), `crates/maos-eval/src/task_crash/kill.rs` and `results.rs`; `crates/maos-bin/tests/task_crash_baseline_43_0.rs` (how a Host is killed and a result recorded).
- `docs/formal/transition-map.md` and `xtask/src/check_trace.rs` (story 43.1): the map and the trace gate this story completes; `docs/controls/failure-modes.toml`: the two rows.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#8-seam-c5-recovery
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#9-crash-matrix
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (attempts_and_recovery, crash_points)

## Notes

- Decision (operator, 2026-12-24): OD-1 B and OD-2 B release this story.
- Decision (operator, 2026-12-24): OD-1 B and OD-2 B release this story; OD-2 B means a duplicate is a second task record per scoped key, a second terminal outcome, a second delivery of one attempt, or a delivery of a class not listed under OD-1.
- The plan checkpoint is a human gate (`hitl`): the first recovery run on a real log is an operator decision point, as the entry says.
- Contradiction, proposed ruling (Sofia, 2026-12-25): the contract says recovery reads 'the store only' yet the design (section 8, pass 1 f) keeps the old-binary scan, which reads the log. The scan only imports tasks the store has never seen; it decides no dispatch. The story keeps both statements and tests that no dispatch decision reads the log.
- Limit stated: a halt held only in the in-memory registry is lost across a kill (E42); K13 pins the consequence (`failed`, never `completed`).
- Open assumption: the harness can change the configured cast between kill and restart for K22 (installed-only, native-only, no target); the 43.0 baseline run does this for `native_only` only, so the harness gains the other two here (`today.reason` in the fixture says so).
- Carried from the 43.3 closure review (2026-12-26): a home with no daemon (only `maos run` or `maos shell` with a door) leaves acknowledged, unfinished tasks queued, and they count against the quotas. This story's recovery must give them an outcome or the limit must be ruled.
