---
title: 'pch/43.7 Task text and answers leave every audit row'
type: feature
ticket: 7
created: '2026-12-28'
status: in-review
baseline_revision: '6c6c673b'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-task-text-and-answers-leave-every-audit-row.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-iac/src/adapter.rs
  - crates/maos-bin/src/installed_spirits.rs
  - crates/maos-bin/src/native_task.rs
---

# What changed

- `IacBusAdapter::deliver_directed_task(frame, &DirectedTaskDelivery)`: refuses unless the frame id is the attempt id,
  the kind `TaskAssign` and the sender the shell pseudo-address; the row is `{"TaskAssign":{attempt_id,len,scope_count}}`.
- The reply row of the one-shot Task route and Mira's `task.reply` row are `{"TaskComplete":{"len":n}}`.
- `run_turn` takes the directed task id (`None` is a shell turn) and builds the selector itself.
- FR4 `TaskReply` accepts `len`, or `result` in rows written before this story.
- Control `task_audit_projection`; claim row B6 rewritten.
- Trace events `assignment_row`, `mailbox_delivery`, `reply_produced` and `terminalize` for installed Spirits.

# Verified readers of the old row shapes

`TaskLog::read_back` (legacy import; reads only rows of older binaries), `fr4_classifier.rs` (migrated),
`native_task_22_8.rs` and `directed_task_22_4.rs` (migrated). The journey crate finds reply rows by correlation only.

# Deviations from the story

1. **Native Mira emits no delivery or reply event.** She has no assignment row, so her completed commits, their terminal
   rows and retirements stay untraced.

# Verification (2026-12-28)

- `maos-bin`, `maos-iac`, `maos-audit`, `maos-task-store`: 3499 of 3507, the 8 failures being the known
  `spawned_scope_17_3c` and signed `wasm_skill_authoring_20_8` environment failures; journey crate 27 of 27.
- Graded task-crash run 17 of 17; `check-trace` passes on 21 traces, 15 of them with a completed commit.
- Sentinel scan over log, write-ahead log, segments and an exported evidence bundle; with the projection disabled it
  finds the task text in the WAL.
