# Transition-to-code map

Each action of `TaskOrdering.tla` is mapped to the code site that performs it and to the trace event it emits
(`maos.task-trace.v1`, checked by `cargo xtask check-trace`). Sites marked **new** are created by the story named in
the last column; today's code is cited where it already exists. The code sites are named by function, not by line.

Rows are listed only for transitions the code emits today (status `emitted`) or that a named later story will emit (status `planned`). The interim recovery of 43.3 (`TaskStore::start`, `recover_interim`) has no row: story 43.8 replaces it with `boot`, `recover` and `boot_complete`. The real graded traces of the crash harness are the input of `check-trace`.

A later story that adds a write adds its row and its emitter in the same story. `docs/formal/run.sh map` fails when
this table and the specification's actions are not one set, or an event name appears twice; the unit tests of
`xtask/src/check_trace.rs` fail when an event name here is unknown to the gate or the reverse.

| Action | Model operator | Code site | Event | Story | Status |
|---|---|---|---|---|---|
| `client_request` | `ClientRequest` | `DirectedTasks` accept entry (`directed_task.rs`), reached from the door `ask` admission, `operator_door.rs` (`accept_admitted`); A2A `accept_peer`, `a2a_authority.rs`; the event is emitted by the one intake they share, `DirectedTasks::accept_as`, `directed_task.rs`, before the store accept (`TaskStore::trace_event`, a build with `crash-points` only) | `client_request` | 43.3 | emitted |
| `store_commit` | `StoreCommit` | **new** `TaskStore::accept`, one `BEGIN IMMEDIATE` transaction, `crates/maos-task-store`; emitted by the handle after the durability check, never for a replay, a refusal or a fence (`trace.rs`) | `store_commit` | 43.2, 43.3 | emitted |
| `replay` | `Replay` | `TaskStore::accept`, branch that answers an identical retry with the original task (`crates/maos-task-store`); nothing is written | `replay` | 43.3 | emitted |
| `acknowledge` | `Acknowledge` | the door and the A2A listener write the acceptance answer after the commit (`operator_door.rs`, `a2a_listener.rs`), crash-points build | `acknowledge` | 43.3 | emitted |
| `acceptance_append` | `AcceptanceAppend` | log `append_task_event` of the acceptance row and its claim, `maos-iac` `transparency_log/task_claims.rs`; the event is emitted by `DirectedTasks::confirm_acceptance` (`directed_task/acceptance.rs`) on `Written` only, never on `AlreadyExists`, and before the kill point `audit.append_once.after_commit` | `acceptance_append` | 43.4 | emitted |
| `marker` | `Marker` | `TaskStore::mark_acceptance_logged` (`log_markers.rs`): `acceptance_logged = 1`, in its own transaction after the row or its claim exists | `acceptance_marker` | 43.4 | emitted |
| `enqueue` | `Enqueue` | queue insert that wakes `pump`, `directed_task.rs`: `DirectedTasks::release` and the registration's requeue, each only for a task whose marker is set, the event emitted before the push | `enqueue` | 43.4 | emitted |
| `begin_attempt` | `BeginAttempt` | `TaskStore::begin_attempt` (`attempts.rs`), emitted after the commit and its durability check | `begin_attempt` | 43.5 | emitted |
| `dispatch_marker` | `DispatchMarker` | `TaskStore::mark_dispatching`, its own transaction, before the router or the native runner is called | `dispatch_marker` | 43.5 | emitted |
| `assignment_row` | `AssignmentRow` | router row write in `deliver_typed_inner` (`crates/maos-iac/src/adapter.rs`), the metadata projection of a directed assignment; emitted by `run_turn` (`installed_spirits.rs`) when the row was `Written`. Native Mira writes no assignment row | `assignment_row` | 43.7 | emitted for installed Spirits |
| `mailbox_delivery` | `MailboxDelivery` | `drr.submit_correlated` after `Written` (`adapter.rs`); emitted by `run_turn` with `assignment_row`, when the delivery call returned | `mailbox_delivery` | 43.7 | emitted for installed Spirits |
| `reply_produced` | `ReplyProduced` | reply row and mailbox `validate`, `adapter/mailbox.rs`; emitted by `run_turn` when the turn handed back the answer | `reply_produced` | 43.7 | emitted for installed Spirits |
| `terminalize` | `Terminalize` | `TaskStore::terminalize(task, attempt, proposal)` winning a completed proposal, emitted by the handle when the turn traced its reply | `terminalize` | 43.6, 43.7 | emitted for installed Spirits |
| `terminalize_fail` | `TerminalizeFail` | `TaskStore::terminalize` winning a proposal that is not completed (`failed`, `halted`, `orphaned`), emitted by the handle after the durability check; a boot records it once for a commit a kill cut off from its event | `terminalize_fail` | 43.6, 43.8 | emitted |
| `fail_unstarted` | `Recover`, `BootComplete` | `TaskStore::fail_unstarted` (`spirit_unloaded`, `assertion_not_replayable`, `accept_audit_unavailable`); the store emits it from 43.3, on the commit that ended the task | `fail_unstarted` | 43.3, 43.8 | emitted |
| `terminal_append` | `TerminalAppend` | log `append_task_event` of the terminal row after the commit, then `terminal_logged = 1` (`DirectedTasks::journal_terminal`, reached through `DirectedTasks::publish`); emitted for every task whose terminal commit is traced (not yet a completed one) | `terminal_append` | 43.4, 43.6, 43.7 | emitted except for completed native tasks |
| `crash` | `Crash` | the process kill of the crash suite; the harness prints `crash-point <name>` (`maos-eval` `task_crash/kill.rs`, `announce`); recording it as an event is not done yet | `crash` | 43.8 | planned |
| `boot` | `Boot` | `DirectedTasks::recover` (`directed_task/recovery.rs`), at its start, the store open and nothing registered | `boot` | 43.8 | emitted |
| `recover` | `Recover` | recovery pass 1, one event per non-terminal task read (`directed_task/recovery.rs`) | `recover` | 43.8 | emitted |
| `boot_complete` | `BootComplete` | `DirectedTasks::boot_complete` (pass 2), after the last registration | `boot_complete` | 43.8 | emitted |
| `rotate_and_expire` | `RotateExpire` | segment seal and expiry; the Host's rotation task and the `audit rotate` door verb (`audit_rotation.rs`) record it to the trace sink installed for the process (`maos_task_store::trace::global_event`), after a pass that sealed or expired a segment | `rotate_and_expire` | E36, 43.4 | emitted |
| `restore_log_alone` | `RestoreLog` | operator restore of the log database alone; the restore harness of the crash suite | `log_restore` | 43.11 | planned |
| `claim_retirement` | `RetireClaims` | claim retirement, the log transaction of step 2 (`TransparencyLogAdapter::retire_task_claims`, called by `DirectedTasks::retire_claims_of`); emitted for a task whose `terminal_append` is traced, since the edge needs it | `claim_retire` | 43.4, 43.7 | emitted except for completed native tasks |
| `checkpoint` | `Checkpoint` | `maos-tlog` `cycle.rs` `publish_head`; no other action waits for it | `checkpoint` | E36, emitter 43.4 | planned |
| `erase` | `Erase` | **new** erasure transaction 1 and 2, `crates/maos-task-store` | `erase` | 43.10 | planned |
