---
id: 7
type: story
title: "Task text and answers leave every audit row"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R8]
okrs: [OKR-7]
invariants: [INV-11, INV-5]
context: [crates/maos-iac/src/adapter.rs, crates/maos-bin/src/installed_spirits.rs, crates/maos-bin/src/native_task.rs, crates/maos-audit/src/fr4_classifier.rs, RELEASE-HOLDS.md]
after: [6]
refined: true
hitl: false
risk: high
---

# Task text and answers leave every audit row

## Description

Takes the task text and the answer out of every audit row. Directed-task assignment and reply writers produce a metadata-only projection (attempt id, kind, byte length, scope count) chosen by a trusted `DirectedTaskDelivery {task_id, attempt_id}` argument that this story adds to the router's `deliver_typed_inner` and to the scheduled write path, because `deliver_typed(frame, pid, token)` carries no task label today. The router checks that the frame id equals the attempt id, the kind is `TaskAssign` and the sender is the shell pseudo-address; only `run_turn` with `ReplyLabel::Task` builds the argument, so shell REPL turns and every other caller are unchanged. The delivered frame is unchanged, a payload the projection cannot describe refuses the write, native Mira writes a length-only reply row, and the readers of the old row shapes are migrated in the same story. The sentinel test finds neither text nor answer in any row, segment, WAL or exported bundle.

## Requirements

- **R8 (43.7; INV-11):** When a directed task is assigned or answered, the audit row shall hold metadata only, on both the installed and the native runner and in every exported evidence artifact, while the caller-facing result stays as peers see it today.

## Acceptance from the design

- **Trusted selector.** `DirectedTaskDelivery {task_id, attempt_id}` is a new parameter of `deliver_typed_inner` and of the scheduled path (`drr.submit_correlated` into `insert_routed_frame_correlated`); `deliver_typed` passes `None`. The router checks `frame_id == attempt_id`, kind `TaskAssign` and the shell pseudo-address `@maos-shell`, else refuses.
- **Who builds it.** Only `run_turn` with `ReplyLabel::Task` constructs it. `ReplyLabel::Shell` goes through the same pseudo-address and the same `run_turn` and is not changed; a test covers the direct and the scheduled write path.
- **Assignment projection.** The audit row of a directed-task assignment holds the attempt id, kind, byte length of the goal and scope count; the delivered frame, and so what the Spirit receives, still carries the text. The scheduled path projects too.
- **Reply projection.** The reply row of an installed Spirit holds metadata only (the one-shot Task reply route, not the argument, selects it); native Mira writes `{len}` and returns the answer to the pump alone; the answer no longer enters `task.reply` for new rows. Historic rows are not changed.
- **Unknown shape refuses.** A payload the projection cannot describe refuses the write and nothing is delivered (fault test `task_audit::unknown_payload_shape_refuses_the_write`).
- **Scope.** Delegation and Spirit-to-Spirit frames are not changed; secret-pattern redaction stays and is not task-text suppression.
- **Caller-facing result.** The redacted text of story 43.6 is separate from the audit row: GET and the A2A view return the same answer after a restart and an A2A peer gets the redacted text exactly as before.
- **Readers migrated.** The story lists every reader of the old row shapes and migrates each in the same story: the FR4 writer-shape pin for `native_task.rs` `turn` (`fr4_classifier.rs`), the tests that read `task.reply`, `maos.task-reply` or the `TaskAssign` goal from the log, the `TaskHost` implementers in tests, and the import scan of 43.3 (which reads historic rows). The list is verified by the story; this refinement's list is incomplete.
- **Sentinels.** Distinct text and answer sentinels run through an installed WASM runner and through native Mira appear in no log row, no segment, no WAL and no evidence bundle exported after the run, and appear only after decrypt in the task store.
- **Claim rows.** `RELEASE-HOLDS.md` row B6 (the task text reaches the log in the `TaskAssign` row) is rewritten; the row says what remains (historic rows, delegation and Spirit-to-Spirit frames).
- **Control.** `task_audit_projection` (`closed`) with the fault test above.

## Crash hooks and frozen cases

This story declares no crash-point hook (no point has `hook_story` 43.7) and turns no frozen case green; its proof is the sentinel scan and the projection tests. The trace emitter for the projection write is added to the map.

## Invariants & Boundaries

- Binding invariants: `INV-11` (payloads out of the signed log), `INV-5` (fail closed)
- Must not change: The delivered frame and its mailbox path: the Spirit still receives the text; only the journalled copy changes.
- Must not change: Shell REPL turns and every non-task caller of `deliver_typed`: bytes of their rows are identical before and after.
- Must not change: Historic rows: nothing rewrites or migrates an old row; the importer still reads their old shapes.
- Must not change: E36's signed rows and the schema v1 bundle files; the kernel (`maos-kernel-core` gains no tokei line; if the adapter change reaches it the story offsets it).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R8 (assignment sentinel) | Run an installed Spirit task with a unique text sentinel; scan every log row, every segment, the WAL and an evidence bundle exported afterwards | The sentinel appears in none; it appears after decrypt in the task store; the Spirit received it | Hermetic test with a byte scan. Planted red: leave the goal in the projection: the scan finds it |
| Req R8 (reply sentinel) | Run the same through native Mira with an answer sentinel | Absent from rows, segments, WAL and bundle; present in the store after decrypt; GET returns it | Same. Planted red: keep `result` in `task.reply`: the scan finds it |
| Req R8 (shell unchanged) | A shell REPL turn through the same pseudo-address on the direct and on the scheduled write path | Its rows are byte-identical to the pre-change shape | Golden-row test of both paths. Planted red: project every `@maos-shell` frame: the shell rows change and the test fails |
| Req R8 (scheduled path) | A task assignment written through `submit_correlated` | The row is projected | Test. Planted red: project only on the direct path: the scheduled row holds the text and the test fails |
| Req R8 (selector checks) | Supply an attempt id that differs from the frame id; a kind other than `TaskAssign`; a sender other than the shell address | Each refused, nothing written or delivered | Router tests. Planted red: skip the id check: a mismatched frame is written and the test fails |
| Req R8 (unknown shape) | Plant a payload shape the projection cannot describe | The write is refused and nothing is delivered | Fault test `task_audit::unknown_payload_shape_refuses_the_write`. Planted red: fall back to the raw payload: the row holds the text and the test fails |
| Req R8 (peers) | An A2A peer task and a door task, before and after a restart | Same redacted answer as before this story; GET equals the A2A view | `a2a_listener_23_5` and door tests. Planted red: return the projection to the peer: the peer sees a length and the test fails |
| Req R8 (readers) | The migrated readers: FR4 classifier on new rows, the import scan on a historic row | New rows classify; historic rows still import | Classifier and import tests. Planted red: drop the new shape from the classifier: the view reds and the test fails |
| Req R8 (history) | A log containing historic assignment and reply rows | Unchanged bytes after the story's migration | Row-digest test. Planted red: rewrite history: the digest changes and the test fails |
| Claim row | Read row B6 after the story | It states the new rule and what remains | Text test. Planted red: leave the old sentence: the test fails |
| Control | `cargo xtask check-failure-modes` | `task_audit_projection` is `closed` with an existing test | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run a task with a unique text and a unique answer through an installed Spirit and through native Mira and scan every log row, segment, WAL and a fresh evidence bundle: neither sentinel appears, and both decrypt from the task store; run a shell REPL turn and see its rows unchanged on the direct and scheduled paths; plant an undescribable payload and see the write refused.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-iac/src/adapter.rs:743` `deliver_typed(frame, pid, token)` (no task label), `:815` `deliver_typed_inner`, `:1015-1040` the payload serialisation to the log row (`serde_json::to_vec(&frame.payload)`; the `independent_root` branch edits `TaskAssign`), `:1178` and `:1710` `drr.submit_correlated`, `:1209` the `Written` branch, `crates/maos-iac/src/adapter/transparency_log.rs:1651` `insert_routed_frame_correlated`, `:1704`: where the projection and the selector go.
- `crates/maos-bin/src/installed_spirits.rs:497` `run_turn` (builds the `TaskAssign` frame at `:520-550`; `ReplyLabel` at `:349-355`, `:587-599`), `crates/maos-iac/src/adapter/mailbox.rs:360` `ReplyLabel`, `:153` `SHELL_REPLY_DESTINATION`, `:157` its test: the only constructor of the new argument and the unchanged shell route.
- `crates/maos-bin/src/native_task.rs:262-282` the `task.reply` row with `{TaskComplete:{result}}`: becomes `{len}`.
- `crates/maos-audit/src/fr4_classifier.rs:~718-725` the `native_task.rs`/`turn`/`task.reply` writer-shape pin with payload type `TaskReply`: migrated with the row.
- Readers of the old shapes (grep of `task.reply`, `maos.task-reply` and the `TaskAssign` goal): `crates/maos-bin/src/directed_task.rs:1387` `reply_result` and `:1506` `read_back` (removed in 43.6 except the import scan), and tests `directed_task_22_4.rs`, `native_task_22_8.rs`, `a2a_listener_23_5.rs`, `agents_session_22_5.rs`, `audit_query_20_3c.rs`, `epic_dispatch_19_1.rs`, `cross_team_*`, `delegation_leg_1a.rs`; the `TaskHost` implementers `a2a_authority_23_5.rs:47`, `a2a_listener_23_5.rs:52`, `assertion_scope_23_2.rs:48`, `native_task_22_8.rs:113`, `operator_reads_24_1.rs:39`, `support/ask_task_host_24_1.rs:22` and `:126`, `task_registry_22_4.rs:64`: each migrates when 43.3 and 43.6 remove `TaskHost` methods and 43.7 changes the row shapes.
- `RELEASE-HOLDS.md:148` row B6 (rewritten here), `docs/controls/failure-modes.toml`: `task_audit_projection`.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#6-seam-c3-the-log
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (log.assignment_and_reply_projection)
- architecture — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md (C11)

## Notes

- Rewrites the RELEASE-HOLDS.md row B6 in this story. Delegation and Spirit-to-Spirit frames are outside this change.
- Contradiction, proposed ruling (Sofia, 2026-12-25): the contract says reply rows 'use the one-shot Task reply route, not the argument'; the route lives in the mailbox (`ReplyLabel`, `reply_correlation`). The projection for the reply is therefore selected where the mailbox writes the Task reply row, and the builder shows by test that a `ReplyLabel::Shell` reply is not projected.
- Contradiction, proposed ruling: the epic list of readers of the old shapes is explicitly 'not yet verified' (design section 6); the builder opens each reader first and the story's plan carries the verified list, because a reader that needs the text from the log stops the story for a design decision.
- Limit stated, not fixed: rows written before this story still hold the text; the claim row says so. E36 bundles exported before the story still carry them.
- The `crash-points` feature is not involved; the story's proof is by scan, not by kill.
