---
id: 5
type: story
title: "Each dispatch has its own id and a store marker, so an authorised retry is really delivered and no log loss can look like never sent"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R6]
okrs: [OKR-7]
invariants: [INV-1, INV-2, INV-5]
context: [crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/installed_spirits.rs, crates/maos-bin/src/native_task.rs, crates/maos-bin/src/spirit_session.rs, crates/maos-iac/src/adapter.rs, spirits/mira/src/task.rs]
after: [4]
refined: true
hitl: false
risk: high
---

# Each dispatch has its own id and a store marker, so an authorised retry is really delivered and no log loss can look like never sent

## Description

Separates the task from its attempts. Each dispatch gets its own committed attempt id, which becomes the `TaskAssign` frame id, the reply correlation, the `turn:` ledger key and the orphan key, so a retry is a new frame the router will write and deliver instead of a `Duplicate` that delivers nothing. A store marker, `attempt.dispatch_possible`, is committed and synced before the router (installed Spirits) or `handle_task` (native Mira) is called; it, and never a log row or the frame-id index, is the evidence that a dispatch may have happened. Runners declare a class for each input, the new Host keys `replay_safe_classes` (empty by default, OD-1 B) and `max_dispatches` (2) feed a pure re-run gate that story 43.8's recovery calls, and `native.mira.peer_signal` is re-run only with no inference port. The assignment-row fault case K41 turns green.

## Requirements

- **R6 (43.5; OKR-7):** When an attempt is dispatched, it shall have its own durable id and a durable store marker for possible dispatch, so that an operator-authorised retry of a declared safe class is delivered under a new id, and a store marker committed before delivery means no log loss or expiry can make a possibly dispatched attempt look never sent.

## Acceptance from the design

- **Attempts.** `begin_attempt` runs one store transaction: insert attempt `n+1` (unique `(task_id, n)`) with a fresh ULID, set `task.current_attempt` and `state = running`. The attempt id is never reused and is distinct from the task id.
- **Attempt id is the wire id.** The attempt id is the `TaskAssign` `frame_id` (today `pump` turns the task id into the 16 bytes at `directed_task.rs:1075-1096`), the reply route correlation (`reply_correlation(Task, attempt_id)`), the `turn:<attempt ulid>` ledger key and the `task.orphaned` correlation, so `orphan_row` looks for the attempt.
- **Dispatch marker.** `mark_dispatching` is its own store transaction that sets `attempt.dispatch_possible = 1`, committed and synced, before the router (installed) or `handle_task` (native) is called. A kill between the commit and the call restarts as marker set. No dispatch claim is written to the log.
- **Runner contract.** `TaskRunner::run` and `run_peer` receive an attempt context `{task_id, attempt_id, effect_key, class}`; `TaskRunner::class_for(input)` returns `{id, effect: side_effect_free | effect_keyed | unknown}`. The effect key is `task_id` plus class id, stable across attempts, delivered to native runners and fixture receivers only; installed Spirits have no field for it, so no installed class is effect-keyed (a claim boundary).
- **Classes.** `native.mira.peer_signal` is `side_effect_free` only when the peer text parses as a valid `AnomalySignal` before any inference is considered (`spirits/mira/src/task.rs:343`); a re-run attempt of it gets no inference port, proved by a test port that fails when called. `native.mira.peer_free_text`, `native.mira.operator_turn` and every `installed.<spirit>` are `unknown`; free text is never re-run. `class_id` is persisted at accept (43.3) and the attempt row copies it.
- **Host keys.** `[host.tasks].replay_safe_classes` (absent means empty: no class is re-run) and `[host.tasks].max_dispatches` (absent means 2), additive, validated at boot with the Host's env contract.
- **Re-run gate.** One pure function answers whether a possibly dispatched attempt may be re-run: its persisted class is declared `side_effect_free` or `effect_keyed`, the operator lists it, dispatches with `dispatch_possible = 1` are below `max_dispatches`, and the task does not `requires_assertion`. It refuses an unlisted class, an `unknown` effect, a `requires_assertion` task and a count at `max_dispatches`. Recovery (43.8) calls it; this story does not run recovery.
- **Assignment-row fault (K41).** When the router's assignment-row write fails after the dispatch marker (`dispatch.assignment_row_fault`), the router delivers nothing (it delivers only when its row write returns `Written`), the attempt ends `failed` `dispatch_refused` and an unsafe class is never retried. The task reads the same after one clean restart.
- **Delivery.** With the first attempt's marker and assignment row committed and nothing delivered, a second attempt through `begin_attempt` has a new frame id, the router writes and delivers it, the Spirit receives exactly one assignment and its reply correlates to the second attempt; the same holds for native Mira. A mutant that reuses the task id as frame id delivers nothing and fails.
- **Expiry and log loss.** A segment expiry after the marker leaves the store marker intact and the frame-id lookup empty; a log restored alone to before the assignment row leaves recovery's decision unchanged.
- **Control and trace.** `task_attempt` (`closed`; fault test `task_attempt::duplicate_frame_id_is_never_reused_on_retry`) is added; the attempt, marker and dispatch emitters and their map rows are added.

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.5): `attempt.after_begin_commit` (kill, after `begin_attempt` committed and before `mark_dispatching`), `dispatch.after_marker` (kill, after `mark_dispatching` committed and synced and before the router or `handle_task` is called), `runner.mid_turn` (kill, while the runner executes the turn after the assignment was delivered), `attempt.second_dispatch_marker_commit` (kill, after the second `mark_dispatching` of one task committed, before delivery), `attempt.second_begin_commit` (kill, after the second `begin_attempt` committed, before `mark_dispatching`), `dispatch.after_marker_then_expiry` (kill, as `dispatch.after_marker`; the harness then expires the segment holding the assignment row before the restart) and `dispatch.assignment_row_fault` (fault, an injected I/O error at the router's assignment-row write after the marker; no kill). The router hook lives in `maos-iac`, so the router file names the `crash-points` feature.

Frozen case this story turns green: **K41** (`failed:dispatch_refused`, 0 deliveries, same after a clean restart). The cases whose points this story hooks but whose outcomes need recovery are graded in 43.8 (K08 to K13, K18, K21, K22, K32 to K35); until then their hooks are declared and their cases are not run on a story branch.

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-1` (kernel invariants hold (I2, log before deliver)), `INV-2` (no new outbound path), `INV-5` (fail closed)
- Must not change: The delivered frame and what a Spirit receives: only its id changes (task id to attempt id); the goal text, scope and lineage are as today (the row projection is 43.7).
- Must not change: Shell REPL turns (`ReplyLabel::Shell`): they keep their frame ids and routes.
- Must not change: The router's duplicate rule: a repeated frame id still returns `Duplicate` and delivers nothing; attempts avoid it by never repeating an id.
- Must not change: The empty default of `replay_safe_classes`: no class is re-run unless the operator lists it.
- Must not change: The frozen fixture, the evaluator and the kernel (`maos-kernel-core` gains no tokei line).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R6 (own id) | First attempt marked and assigned but not delivered; begin a second attempt; run it | Second frame id differs; the router writes and delivers; the Spirit sees exactly one assignment; its reply correlates to attempt 2 | Installed-runner and native tests. Planted red (mutant `retry_reuses_task_id_as_frame_id`): reuse the task id: the router returns `Duplicate`, nothing is delivered and the test fails |
| Req R6 (marker before call) | Kill at `dispatch.after_marker`; restart and read the store | `dispatch_possible = 1`; a kill between the attempt commit and the marker leaves 0 (`attempt.after_begin_commit`) | Child-process test. Planted red: call the router before `mark_dispatching`: a kill after the call restarts with marker 0 and a delivery counted, and the test fails |
| Req R6 (K41) | Inject an append error at the assignment row after the marker; read live; restart; read | `failed:dispatch_refused`, 0 deliveries, unchanged after the restart; the unsafe class is not retried | Graded `task_crash::k41_*`. Planted red: deliver on `Duplicate` or on an error: a delivery is counted and the test fails |
| Req R6 (expiry) | After the marker, expire the segment holding the assignment row | The store marker is intact, the frame-id lookup is empty, the recovery decision (as the pure gate computes it) is unchanged | Test. Planted red (mutant `dispatch_evidence_read_from_frame_id_index`): read dispatch from the log: the decision flips and the test fails |
| Req R6 (log restored alone) | Restore only the log to before the assignment row | Gate decision unchanged: unsafe class does not re-run; zero redeliveries | Test over the gate. Planted red (mutant `log_only_restore_authorises_redelivery`): consult the log: the decision flips and the test fails |
| Req R6 (classes) | A valid `AnomalySignal`, free peer text, an operator turn and an installed Spirit | `peer_signal` side-effect-free; the other three `unknown`; free text never eligible | Class tests. Planted red: class every peer text as signal: free text becomes eligible and the test fails |
| Req R6 (no inference port) | Re-run a signal attempt with an inference port that fails when called | Completes; the port is never called | Native test. Planted red: pass the port on a re-run: the port is called and the test fails |
| Req R6 (effect key) | Two attempts of a native signal task against a fixture receiver that enforces the effect key | One effect | Fixture receiver test. Planted red: a new effect key per attempt: two effects and the test fails |
| Req R6 (gate) | Gate inputs: unlisted class; `unknown` effect; `requires_assertion`; count at `max_dispatches`; all satisfied | Refuse, refuse, refuse, refuse; allow | Table test. Planted red: drop `max_dispatches`: a third dispatch is allowed and the test fails |
| Req R6 (keys) | Boot with `replay_safe_classes` absent, empty, listing an unknown class, and `max_dispatches = 0` | Absent and empty mean no re-run; an unknown class and zero are refused at boot with `host_config_setting` | Host-config tests. Planted red: default the list to the signal class: a re-run is allowed and the test fails |
| Control | `cargo xtask check-failure-modes` | `task_attempt` is `closed` with an existing test | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the graded `task_crash::k41_*` test and see `dispatch_refused` with zero deliveries; run the attempt tests and see a second attempt delivered under a new frame id with its reply correlated to it, a marker committed before the router call, and a signal re-run that never calls its inference port; check the gate refuses an unlisted class, an unknown effect, an assertion task and the dispatch limit.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/directed_task.rs:883` task id minted (`ulid::Ulid::new()`), `:1012` `pump`, `:1075-1096` the task id turned into `ulid.to_bytes()` and passed to `runner.run` / the peer path, `:213` `TaskRunner` (`run`, `run_peer` at `:224`; `class_for` and the attempt context are new), `:1128` `finish`, `:1201` `orphan_row_within_grace`, `:283-284` `orphan_row` (looks for `turn:<task_id>`).
- `crates/maos-bin/src/installed_spirits.rs:497` `run_turn` (frame built at `:520-550` with `frame_id` the task id; `iac.deliver_typed(frame, 0, None)` at `:559`; a dispatch error becomes `TurnFailure::DispatchRefused`), `:580` `PortRunner`; `crates/maos-bin/src/spirit_session.rs:281` `arm_labelled` (arms the reply route with the frame id).
- `crates/maos-bin/src/native_task.rs:299` `MiraRunner`, `:300` `run`, `:324` `run_peer`, `:269-276` the `task.reply` row; `spirits/mira/src/task.rs:343` the `AnomalySignal` parse, `:347-371` the free-text path to `port.complete`, `:378` `check_signal`, `:395` `handle_task`: the class decision and the no-inference re-run.
- `crates/maos-iac/src/adapter.rs:743` `deliver_typed`, `:815` `deliver_typed_inner`, `:1209` the `Written` branch (nothing is delivered unless the row write returned `Written`), `:1178` `drr.submit_correlated`: the router and where `dispatch.assignment_row_fault` goes; `crates/maos-iac/src/adapter/mailbox.rs:360` `ReplyLabel`, `:374` `reply_correlation`, `:280-300` `validate` (refuses a reply of another attempt).
- `crates/maos-bin/src/host_config.rs` and `crates/maos-bin/src/env_contract.rs` (the `[host.tasks]` table: `replay_safe_classes`, `max_dispatches`; windows and caps arrived in 43.2 and 43.3), `xtask` `check-env-contract`: the additive keys.
- `crates/maos-task-store` (`attempt` table, `begin_attempt`, `mark_dispatching`, the gate function).
- `docs/controls/failure-modes.toml`, `xtask/src/check_failure_modes.rs`: `task_attempt`.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#7-seam-c4-attempts-delivery-and-the-terminal-commit
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (identities, attempts_and_recovery, log.dispatch_claim)

## Notes

- Decision (operator, 2026-12-24): OD-1 B releases this story, with the empty replay-safe list as the default. Attempt identity precedes the terminal commit and the row projection because both name the attempt. No installed Spirit has a field to receive an effect key, so none is effect-keyed here; that limit is a claim boundary.
- Contradiction, proposed ruling (Sofia, 2026-12-25): seven hooks of this story belong to cases that are graded in 43.8, and the evaluator reports a hook declared in source for a case reported not run as an integrity fault. Resolved by the grading rule above: a story's tests grade its own cases; the full result file, in which all 51 cases run, exists only from 43.15 (and 43.14's report), so no result file with a declared-but-unrun case is produced on a story branch.
- Decision (operator, 2026-12-24): OD-1 B with the empty list; the only class that can qualify is `native.mira.peer_signal`. Limit stated, not fixed: no installed Spirit can be effect-keyed.
- Assumption: the router's `Written`-only delivery rule (`adapter.rs:1209`) is the reason K41 delivers nothing; the story proves it with the fault rather than relying on this note.
- Open assumption: the native path (`handle_task`) can be given a marker commit before its call without changing Mira's turn semantics; `spirits/mira/src/task.rs` is read to line 371 only (design section 16), so the builder reads `handle_task` in full first.
- Open: 43.5 ends with a task that may be re-run by the gate only in tests; real recovery-driven retries arrive in 43.8.
