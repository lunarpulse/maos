# Transition-to-code map

Each action of `TaskOrdering.tla` is mapped to the code site that performs it and to the trace event it emits
(`maos.task-trace.v1`, checked by `cargo xtask check-trace`). Sites marked **new** are created by the story named in
the last column; today's code is cited where it already exists. The code sites are named by function, not by line.

A later story that adds a write adds its row and its emitter in the same story. `docs/formal/run.sh map` fails when
this table and the specification's actions are not one set, or an event name appears twice; the unit tests of
`xtask/src/check_trace.rs` fail when an event name here is unknown to the gate or the reverse.

| Action | Model operator | Code site | Event | Story |
|---|---|---|---|---|
| `client_request` | `ClientRequest` | door `ask` admission, `operator_door.rs` (`accept_admitted`); A2A `accept_peer`, `a2a_authority.rs`; the event is emitted by the one intake they share, `DirectedTasks::accept_as`, `directed_task.rs`, before the store accept (`TaskStore::trace_event`, a build with `crash-points` only) | `client_request` | 43.3 |
| `store_commit` | `StoreCommit` | **new** `TaskStore::accept`, one `BEGIN IMMEDIATE` transaction, `crates/maos-task-store`; emitted by the handle after the durability check, never for a replay, a refusal or a fence (`trace.rs`) | `store_commit` | 43.2, 43.3 |
| `acceptance_append` | `AcceptanceAppend` | **new** log `append_once` of the acceptance row and claim, `maos-iac` `transparency_log` (emitted on `Written` only, never on `AlreadyExists`) | `acceptance_append` | 43.4 |
| `marker` | `Marker` | **new** `TaskStore` marker update `acceptance_logged = 1` | `acceptance_marker` | 43.4 |
| `enqueue` | `Enqueue` | queue insert that wakes `pump`, `directed_task.rs` | `enqueue` | 43.3, 43.4 |
| `begin_attempt` | `BeginAttempt` | **new** `TaskStore::begin_attempt` | `begin_attempt` | 43.5 |
| `dispatch_marker` | `DispatchMarker` | **new** `TaskStore::mark_dispatching`, its own transaction, before the router is called | `dispatch_marker` | 43.5 |
| `assignment_row` | `AssignmentRow` | router row write in `deliver_typed_inner`, branch `FrameRowWrite::Written`, `crates/maos-iac/src/adapter.rs` | `assignment_row` | 43.7 |
| `mailbox_delivery` | `MailboxDelivery` | `drr.submit_correlated` after `Written` (`adapter.rs`); caller `run_turn`, `installed_spirits.rs`; native path `MiraRunner`, `native_task.rs` | `mailbox_delivery` | 43.7 |
| `reply_produced` | `ReplyProduced` | reply row and mailbox `validate`, `adapter/mailbox.rs`; `run_turn` reply read | `reply_produced` | 43.6, 43.7 |
| `terminalize` | `Terminalize` | **new** `TaskStore::terminalize(task, attempt, proposal)` winning a completed proposal; replaces `finish`, `directed_task.rs` | `terminalize` | 43.6 |
| `terminalize_fail` | `TerminalizeFail` | **new** `TaskStore::terminalize` with a failure proposal (runner failure, `dispatch_refused`, `retry_exhausted`, `interrupted_effect_unknown`) | `terminalize_fail` | 43.6, 43.8 |
| `fail_unstarted` | `Recover`, `BootComplete` | **new** `TaskStore::fail_unstarted` (`spirit_unloaded`, `assertion_not_replayable`, `accept_audit_unavailable`); the store emits it from 43.3, on the commit that ended the task | `fail_unstarted` | 43.3, 43.6, 43.8 |
| `terminal_append` | `TerminalAppend` | **new** log `append_once` of the terminal row after the commit, then `terminal_logged = 1`; replaces `write_row` for terminal rows | `terminal_append` | 43.6 |
| `crash` | `Crash` | the process kill of the crash suite; the harness prints `crash-point <name>` (`maos-eval` `task_crash/kill.rs`, `announce`) and records the event | `crash` | 43.0 harness, from 43.2 |
| `boot` | `Boot` | Host start, store open before any intake, `main.rs` composition point of the store | `boot` | 43.8 |
| `recover` | `Recover` | **new** recovery pass 1, one event per non-terminal task read | `recover` | 43.8 |
| `boot_complete` | `BootComplete` | **new** `TaskRegistry::boot_complete` (pass 2) | `boot_complete` | 43.8 |
| `rotate_and_expire` | `RotateExpire` | segment seal and expiry, `adapter/transparency_log/rotation.rs` | `rotate_and_expire` | E36, emitter 43.4 |
| `restore_log_alone` | `RestoreLog` | operator restore of the log database alone; the restore harness of the crash suite | `log_restore` | 43.11 |
| `claim_retirement` | `RetireClaims` | **new** claim retirement, the log transaction of step 2 | `claim_retire` | 43.4 |
| `checkpoint` | `Checkpoint` | `maos-tlog` `cycle.rs` `publish_head`; no other action waits for it | `checkpoint` | E36, emitter 43.4 |
| `erase` | `Erase` | **new** erasure transaction 1 and 2, `crates/maos-task-store` | `erase` | 43.10 |
