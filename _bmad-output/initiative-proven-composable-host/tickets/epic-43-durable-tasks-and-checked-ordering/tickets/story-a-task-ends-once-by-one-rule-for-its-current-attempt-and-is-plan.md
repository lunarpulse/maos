---
title: 'pch/43.6 A task ends once, by one rule, for its current attempt, and is read from one place'
type: feature
ticket: 6
created: '2026-12-28'
status: in-review
baseline_revision: 'b6553fb3'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-a-task-ends-once-by-one-rule-for-its-current-attempt-and-is.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-task-store/src/intake.rs
  - crates/maos-task-store/src/annotations.rs
  - crates/maos-bin/src/directed_task.rs
---

# What changed

- `TaskStore::terminalize` names the attempt and returns `Won`, `AlreadyTerminal`, `StaleAttempt`, `Lost` or `Unknown`.
- The stored result is the runner's answer through `redact_free_text`; `TaskHost::reply_result` and
  `TaskLog::reply_result` are gone, so no reply row is read to answer a caller.
- `DirectedTasks::publish` journals the terminal row and wakes waiters once; an unwritten terminal or halt row is tried
  again on the idle tick and at boot.
- `TaskState::Interrupted` is removed. The legacy import reads an unfinished task as `running` and stores it
  `failed:legacy_interrupted`, as before.
- Schema version 2: `task_halt_resolution`, `task_outside_word`, `record_halt_resolution`, `settle_outside_word`;
  `TaskView` gains `attempts_started`, `dispatches_possible`, `halt_resolution`, `outside_word`. `halt.resolve` records
  the annotation; claim kind `halt_resolved`.
- Hooks `reply.after_reply_row`, `terminal.before_commit`, `terminal.sync_fault`, `terminal.after_commit` (both
  terminal routes), `audit.terminal_row.after_commit`, `publish.after_marker`; control `task_terminal`.

# Deviations from the story

1. **Completed commits are not traced yet.** The model puts `reply_produced`, `mailbox_delivery` and `assignment_row`
   before `terminalize`, and story 43.7 owns those emitters. `terminalize_fail`, `terminal_append` and `claim_retire`
   are emitted for every other end. `docs/formal/transition-map.md` records `terminalize` as planned for 43.7.
2. **No publish or view trace events.** `TaskOrdering.tla` has no such actions, and the map gate requires the table and
   the specification to be one set.
3. **The store's reader keeps the name `TaskStore::task`** (the design calls it `view`); it is the only reader.
4. **K15/halted runs on the native Mira.** The installed probe has no input that halts it, and `nash` is not directable.
   The native runner now prints the same `task-delivery` line as the installed session loop, in crash-points builds.
5. **K36 moves `replay_until_ns` into the past while the Host is down**: the replay window has a minimum of one day.
6. **The claim table's `CHECK` gained `halt_resolved`.** The table is from 43.4 and no release has shipped it, so it is
   changed in place; a log written by an unreleased 43.4 build refuses that one row.

# Verification (2026-12-28)

- Graded task-crash run: 17 passed (K01–K07, K14, K15 in three variants, K16, K17, K19, K20, K23, K36 at three steps,
  K40, K41); `check-trace` passes on every trace.
- `maos-bin` task, door, A2A and halt binaries with `maos-iac`: 788 of 790, the two failures being tests of the removed
  reply-row read, since restated; `maos-task-store` 71; `task_log_43_4` 14; journey crate 27 of 27.
- Planted mutants: a second terminal writer and a swapped halt/answer precedence each fail their tests.
- Local gates and `docs/formal/run.sh map` pass.
