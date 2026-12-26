---
title: 'pch/43.5 Each dispatch has its own id and a store marker'
type: feature
ticket: 5
created: '2026-12-25'
status: in-review
baseline_revision: 'f6535cdb'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-each-dispatch-has-its-own-id-and-a-store-marker-so-an-author.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-task-store/src/attempts.rs
  - crates/maos-bin/src/task_attempt.rs
  - crates/maos-bin/src/directed_task.rs
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R6 (epic); INV-1, INV-2, INV-5; OKR-7; the frozen case K41.

**Problem:** The task id is the `TaskAssign` frame id, so a retry is a `Duplicate` the router writes nothing for and delivers nothing; and no store field says a dispatch may have happened, so an expired or restored log can make a possibly dispatched attempt look never sent.

**Approach:** Each dispatch is an attempt row with its own ULID (`begin_attempt`), which is the frame id, the reply correlation and the orphan key. `mark_dispatching` commits and syncs `dispatch_possible` before the router or the native runner is called. Runners declare a class and effect per input; a pure gate, fed only by the store and the Host file, answers whether a possibly dispatched attempt may be re-run.

## Boundaries & Constraints

**Always:** The delivered frame and what a Spirit receives are unchanged but for the id. Shell REPL turns keep their ids and routes. A repeated frame id is still a `Duplicate`. The default of `replay_safe_classes` is empty. No dispatch claim goes to the log.

**Never:** Run recovery (43.8); change the frozen fixture, the evaluator or the kernel; give an installed Spirit an effect key.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| I1 | Second attempt | first marked and assigned, nothing delivered | new frame id, router writes and delivers once, reply correlates to attempt 2 | none |
| I2 | Kill between the attempt and the marker | `attempt.after_begin_commit` | `dispatch_possible = 0` | none |
| I3 | Kill after the marker | `dispatch.after_marker` | `dispatch_possible = 1` | none |
| I4 | Assignment-row write fails (K41) | injected after the marker | nothing delivered, `failed:dispatch_refused`, same after a clean restart | typed |
| I5 | Log loses the assignment row | expiry or restore | gate decision unchanged | none |
| I6 | Classes | valid signal, free text, operator turn, installed Spirit | signal is side-effect-free, the rest unknown | none |
| I7 | Re-run of a signal | inference port that fails when called | completes, port never called | none |
| I8 | Gate table | unlisted, unknown, assertion, count at max, all satisfied | refuse x4, allow | none |
| I9 | Keys | absent, empty, unknown class, `max_dispatches = 0` | none re-run, refused `host_config_setting` | typed |

</frozen-after-approval>

## Code Map

Created: `crates/maos-task-store/src/attempts.rs` (`begin_attempt`, `mark_dispatching`, `abandon_attempt`, `attempts`, `attempt`, `dispatches_possible`), `crates/maos-bin/src/task_attempt.rs` (`Effect`, `ClassDecl`, `AttemptContext`, `effect_key`, `is_known_class`, `may_rerun`), tests `attempts.rs`, `task_attempt_43_5.rs`, harness case K41.
Edited: `intake.rs` (`start` removed, the terminal commit ends the attempt in flight), `directed_task.rs` (`TaskRunner::class_for`, `effect_of_class`, `run_attempt`, `run_peer_attempt`; the pump begins an attempt, marks, then runs; `finish` reads the reply and the orphan row by attempt id), `native_task.rs` (Mira's classes; a re-run of a signal gets no port), `host_tasks.rs` (`replay_safe_classes`, `max_dispatches`), `main.rs`, `installed_spirits.rs` (`runner.mid_turn`), `adapter.rs` and `crash.rs` of `maos-iac` (`dispatch.assignment_row_fault`), `crash_points.rs`, the harness (`delivery_ids`, per-attempt counts) and the tests that matched a delivery by task id, `failure-modes.toml` (`task_attempt`), `RELEASE-HOLDS.md` 43-5.a, `BREAKING.md`.

## Tasks & Acceptance

- [x] Attempts, marker before the call, attempt id as wire id, reply and orphan keys.
- [x] Classes, effect key, gate, host keys.
- [x] Seven hooks and the router fault, declared in source behind `crash-points`.
- [x] K41 case and `task_crash::k41_*`.
- [ ] Everything above is unrun: no cargo this session.

## Rulings and deviations

1. **`run` and `run_peer` keep their signatures.** Thirteen implementers (the Host's two and eleven in tests) take the attempt's 16 bytes as before (`task_id` there is now the attempt id). The context arrives through two new methods with defaults that forward to them, `run_attempt` and `run_peer_attempt`, which the pump calls; Mira overrides the peer one. `class_id` is replaced by `class_for(spirit, peer, input)`.
2. **`abandon_attempt`** is the one way an attempt is replaced (the attempt ends, the task returns to `accepted`). Recovery (43.8) is its caller; here it has tests only.
3. **`host_config_setting`** (the story's code) and not `host_config_tasks` refuses the two new keys; `max_dispatches` is at most 16 (a cap the story does not name).
4. **Hooks.** `dispatch.after_marker_then_expiry` fires at the same place as `dispatch.after_marker`; the second-attempt hooks fire for attempt number 2. `runner.mid_turn` is in `run_turn` after the delivery and in Mira's turn before `handle_task`.
5. **Class ids.** `native.mira.peer_turn` (the 43.3 name) is replaced by `peer_signal` and `peer_free_text`; a stored `peer_turn` is `unknown` and never re-runs.
6. **The router fault** returns an error before the row write, not a panic, so the injected failure ends the attempt `dispatch_refused` as the story states.
7. **Model.** No change: `BeginAttempt`, `DispatchMarker` and the retry path exist in `TaskOrdering.tla`; `abandon_attempt` is its `Recover` of a safe class.

## Review round 2026-12-25

6. K41: the failure is injected into the router's write result (`let write = write?;` in `deliver_typed_inner`), so the delivery that follows is what the case grades; the planted red is to treat that `Err` (or a `Duplicate`) as deliverable, which K41 then fails by counting a delivery.
10. `is_known_class` is replaced by `is_listable_class`: `replay_safe_classes` accepts only `native.mira.peer_signal` and `foreign.<spirit>` (story 38.11; always effect `unknown`, never re-runnable whatever the list). Test `a_foreign_class_is_never_rerunnable_whatever_the_operator_lists` and the host-key test. Constant `CLASS_FOREIGN_PREFIX`.

## Planted reds (run 2026-12-26: every row below fails its named test, sources restored and `cmp`ed)

Run notes: "marker before the call" was planted as "never mark" (the same test fails); "expiry and restore" as a store count that ignores the marker, and `the_decision_reads_the_store...` now pins `dispatches_possible == 1` after the log lost its row; "effect key" is pinned through the pump (`the_marker_is_committed_before_...` records the key handed to the runner), not only by the helper; K41's red fails `k41_...` (run with `-- --ignored`).

Added: accept `installed.<x>` in `is_listable_class` (`host_keys`), let a foreign class qualify in `may_rerun` (`a_foreign_class_is_never_rerunnable...`).


| Control | Mutation | Test that must fail |
|---|---|---|
| own id | frame id = task id in `run_attempt`'s caller | `task_attempt_43_5::duplicate_frame_id_is_never_reused_on_retry`, K41 and every delivery count |
| marker before the call | call the runner before `mark_dispatching` | `the_marker_is_committed_before_the_runner_is_called_and_the_attempt_has_its_own_id` |
| K41 | deliver on `Duplicate` or an error | graded K41 |
| expiry and restore | gate reads the log | `the_decision_reads_the_store_and_the_loss_of_the_log_does_not_change_it` |
| classes | class every peer text as a signal | `a_class_is_decided_from_the_input` |
| no port | pass the port on a re-run | `a_rerun_of_a_signal_gets_no_inference_port` |
| effect key | a new key per attempt | `the_effect_key_is_stable_across_attempts_and_a_receiver_applies_it_once` |
| gate | drop `max_dispatches` | `the_rerun_gate_refuses_each_unsafe_input_and_allows_one_safe_one` |
| keys | default the list to the signal class | `host_keys::replay_safe_classes_default_to_none_and_a_bad_class_or_zero_dispatches_are_refused` |
| control | name a missing test | `cargo xtask check-failure-modes` |

## Lines that need the 36.2-D merge

None in this story's code. The expiry case (`dispatch.after_marker_then_expiry`) is graded in 43.8 and needs the same expiry call as K19.

## Signatures not compiled (check first)

`Some(&attempt.attempt_id)` as `Option<&str>` in the trace calls; `TaskRunner` default methods that call `self.run(attempt.attempt_id, ..)`; `MiraRunner::new` argument order and `PidBoundDiagnosisMemory::new(Weak::new(), ..)` in `task_attempt_43_5.rs`; `InferenceError::Unconfigured`; `insert_frame_event_with_id(..).into_inner()` returning `FrameRowWrite`.
