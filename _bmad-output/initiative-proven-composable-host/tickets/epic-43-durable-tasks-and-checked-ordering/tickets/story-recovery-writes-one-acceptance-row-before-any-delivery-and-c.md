---
id: 4
type: story
title: "Recovery writes one acceptance row before any delivery, and claims retire safely"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R5]
okrs: [OKR-7]
invariants: [INV-1, INV-5, INV-11]
context: [crates/maos-iac/src/adapter/transparency_log.rs, crates/maos-iac/src/adapter/transparency_log/rotation.rs, crates/maos-bin/src/directed_task.rs, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml]
after: [3, '36.2A', '36.2D']
refined: true
hitl: false
risk: high
---

# Recovery writes one acceptance row before any delivery, and claims retire safely

## Description

Gives every committed task exactly one redacted acceptance row in the transparency log before it can be delivered, by a new fallible append-once operation that cannot panic and cannot write twice. Under the rotation gate and one IMMEDIATE transaction it inserts the frame row, whose id is a deterministic function of task id and event kind, together with a permanent claim in `transparency_log_task_events`; a second call returns `AlreadyExists` with the original frame id, also after rotation and segment expiry have removed the row. The task store gets the `acceptance_logged` and `terminal_logged` markers, a boot reconciliation that writes any missing acceptance or terminal row, the `store_opened` claim, and one three-step claim-retirement rule with a byte budget, so claims never grow without bound and a retired task never fences a restore. A live append failure ends the task `failed` `accept_audit_unavailable` and delivers nothing.

## Requirements

- **R5 (43.4; I2, AD-9):** When a committed task lacks its acceptance row, the Host shall append exactly one redacted row through a fallible, E36-aware append-once operation with a permanent claim, before the task may be delivered, including after rotation and expiry, and shall count the claim in E36's rotation accounting.

## Acceptance from the design

- **Append-once.** A new fallible method on the log adapter, over the fallible insert core, takes the rotation gate and one `IMMEDIATE` transaction on a connection from `open_log_connection`, inserts the frame row and the claim `(task_id, event_kind, frame_id, committed_ns)` and returns `Written` or `AlreadyExists(original frame id)`. It never panics; the existing panicking writers are unchanged. No `INSERT OR REPLACE` and no direct segment write.
- **Claim table.** `transparency_log_task_events` has the key `(task_id, event_kind)`, event kinds `accepted`, `terminal` and `store_opened`, a `BEFORE UPDATE` trigger that aborts (as `transparency_log_apply_completion_immutable` does) and a `BEFORE DELETE` trigger that aborts unless `maos_tlog_writer()` is 1, so only the retirement path deletes. It is independent of row retention: segment expiry never removes it. There is no dispatch claim in the log.
- **Frame id.** The frame id is a deterministic function of `(task_id, event_kind)`, so the log's own primary key also refuses a second row while the live row exists.
- **Content.** The row holds task id, Spirit id, origin, actor (erasure-sensitive, handled by E36's forget flow), state or `accepted_ns`, reason code and halt id; never text, result or assertion.
- **Byte accounting.** Claim bytes are charged to E36's `tlog_state.store_bytes` in the inserting transaction (`maos_tlog::charge_row`) and released, with 48 bytes of overhead per row, in the retirement transaction (`release_row`), so `rotation_due` never reads claims as live data. Where no `tlog_state` exists the Host has no counter and nothing is charged (`charge_row` returns `StateAbsent` there).
- **Accept path.** The swallowed success witness of `write_accepted` is replaced by the new call. A live append failure ends the task `failed` `accept_audit_unavailable` through `fail_unstarted` and delivers nothing; the append error is never retried into a second insert. An uncertain claim table fences delivery of that task and inserts nothing.
- **Order.** Store commit, then the acceptance row, then `acceptance_logged`, then the queue. The marker is the only thing that lets a task be queued.
- **Markers and boot reconciliation.** `acceptance_logged` and `terminal_logged` are store columns set by their own transactions. At the boot point story 43.3 created, before intake, reconciliation appends every missing acceptance row (`acceptance_logged = 0`) and every missing terminal row (terminal state with `terminal_logged = 0`), sets the marker after `Written` or `AlreadyExists`, and resumes any pending claim retirement. Story 43.3's interim rule (requeue accepted tasks, fail running ones) stays until 43.8.
- **`store_opened`.** The `store_opened` claim carrying `store_id` is written at first open and backfilled for a store opened by 43.3 before this story.
- **Claim retirement.** When a task is terminal, `terminal_logged = 1` and `replay_until_ns` has passed: (1) a store transaction sets `claims_retiring`; (2) one log transaction deletes the task's claims, releases their bytes plus 48 per row from `store_bytes` and writes a metadata row `task.<id>:claims_retired`; (3) a store transaction sets `claims_retired`. Each step is idempotent and boot repeats whichever is pending. The ledger row of a task is pruned only after `claims_retired` and result retention. The restore condition (story 43.11) reads these markers.
- **Budget.** Claims exist only for tasks that are non-terminal or inside terminal plus the replay window, at most three kinds per task and about 100 bytes each; a long run leaves the claim table bounded and a day-eight reboot of a retired task is healthy.
- **Locks.** E36's lock order is observed; the store's lifetime flock is held throughout and is not part of it; no task transaction or short task mutex is held while taking the rotation gate, `erasure_holds`, the adapter mutex or the log write transaction.
- **Rows and trace.** `task_acceptance_log` and `task_claim_retirement` are added to `failure-modes.toml`, both `closed`, with the fault tests `task_log::append_error_fails_task_and_never_delivers` and `task_log::retirement_killed_between_steps_never_fences_a_healthy_task`; the append and retirement emitters and their transition-map rows are added.

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.4): `audit.append_once.before_commit` (kill, inside the append-once transaction for event kind `accepted`, before COMMIT, armed with `event=accepted` so the boot-time `store_opened` append never fires it), `audit.append_once.after_commit` (kill, after that transaction committed and before the marker, armed with `event=accepted`), `accept.after_marker` (kill, after `acceptance_logged` is set and before the task is queued), `rotation.mid_seal_and_after_expiry` (kill, while a log segment is being sealed; the harness then runs rotation and expiry to completion between the kill and the restart), `claims.retirement_step` (kill, after the retirement step the variant names, armed with `step=N`) and `audit.append_once.fault` (fault, an injected I/O error at the append-once call for event kind `accepted`; the process is not killed). The rotation hook lives in `maos-iac`, so that crate gets a `crash-points` feature.

Frozen cases this story turns green: **K03** (`accepted` row missing after the commit; `completed`, 1 delivery), **K04** (inside the append transaction; `completed`, 1), **K05** (row committed, marker not; `completed`, 1, one row only), **K06** (`accept.after_marker`; `completed`, 1), **K19** (rotation and expiry between kill and restart; `completed`, 1, no second row) and **K40** (append fault at the acceptance row; `failed:accept_audit_unavailable`, 0 deliveries, the same after one clean restart). K36 (hook `claims.retirement_step`) is graded in 43.6 and K22 and K35 use `accept.after_marker` as a setup point in 43.8.

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-1` (kernel invariants hold (I2, log before deliver)), `INV-5` (fail closed), `INV-11` (payloads out of the signed log)
- Must not change: Every existing log writer: the panicking `insert_frame_event*` family and the routed writer keep their behaviour and their I2 guarantee.
- Must not change: E36's rotation, expiry, scrub and checkpoint behaviour: this story adds a table and its triggers beside them and changes none of their results.
- Must not change: Delivery order: nothing is delivered before the acceptance row and its marker; the assignment and reply rows are unchanged here (43.7).
- Must not change: Content: no task text, answer or assertion enters any row or claim.
- Must not change: The frozen fixture and evaluator; the kernel (`maos-kernel-core` gains no tokei line).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R5 (once) | Call append-once twice for `(task, accepted)`; once from two threads | One frame row, one claim; the second call returns `AlreadyExists` with the first frame id | Adapter test. Planted red: use a random frame id: two rows appear and the test fails |
| Req R5 (K03, K04, K05, K06) | Kill at `accept.after_store_commit` (K03, owned here), `audit.append_once.before_commit` (K04), `audit.append_once.after_commit` (K05), `accept.after_marker` (K06); restart | Exactly one redacted acceptance row and no delivery before it; each task `completed` with 1 delivery | Graded `task_crash::k03_*` to `k06_*`. Planted red: queue before the marker: a kill after the queue delivers before the row and the test fails |
| Req R5 (K19 rotation) | Kill while sealing; run rotation and segment expiry; restart | No second insert; a claim naming the original frame id; E36's expiry evidence is present; the test never reads the expired row | Graded `k19_*`. Planted red (mutant `claim_deleted_at_expiry`): delete the claim with the segment: a second row appears and the test fails |
| Req R5 (K40 fault) | Inject an error at the append-once call for `accepted`; read live; restart cleanly; read again | `failed:accept_audit_unavailable`, zero deliveries, identical after the restart | Graded `k40_*`. Planted red: swallow the error and deliver: a delivery is counted and the test fails |
| Req R5 (uncertain claim table) | Make the claim table unreadable for one task | Delivery of that task is fenced; nothing is inserted | Fault test. Planted red: insert a new row on an unreadable table: the row count changes and the test fails |
| Req R5 (retirement) | Kill after each of the three steps; restart; reboot on day eight (simulated clock) | Boot repeats the pending step; the counter falls once by the deleted bytes plus 48 per row; the task reads as before; a retired task never fences | Test with the `claims.retirement_step` hook (the graded K36 variants run in 43.6). Planted red: decrement the counter in step 1: a repeat double-counts and the test fails |
| Req R5 (budget) | A million claim rows; then a long simulated run of tasks | `rotation_due` does not move for the claim rows; the claim table is bounded after retirement | Scale test (reduced in CI). Planted red: do not charge on insert: the trigger moves and the test fails |
| Req R5 (locks) | Run append-once and retirement with the store flock held and the E36 lock-order check | No inversion; no task transaction held while waiting for gate, holds, mutex or log transaction | Lock-order test. Planted red: hold the store transaction across the log call: the check fails |
| Req R5 (boot reconciliation) | A store with tasks missing acceptance and terminal rows; boot | Rows appended once, markers set, queued after the marker; a second boot changes nothing | Boot test. Planted red: append without the claim: a second boot writes a second row and the test fails |
| Req R5 (`store_opened`) | First open; open an existing 43.3 store | The `store_opened` claim exists once with the store id | Test. Planted red: write it on every open: two rows and the test fails |
| Controls | `cargo xtask check-failure-modes` | Both rows `closed` with existing tests | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the graded `task_crash` tests K03 to K06, K19 and K40 and see one acceptance row per committed task, no delivery before it, no second row after rotation and expiry, and a failed task with zero deliveries after an injected append fault; kill after each retirement step and see the counter fall once; reboot on a simulated day eight and see no fence.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-iac/src/adapter/transparency_log.rs:1731-1830` `insert_frame_row_with_correlation` (the fallible core: `Result<FrameRowWrite, rusqlite::Error>`, retained-id check inside the transaction at `:1803`, `FRAME_ROW_INSERT_SQL` at `:632`), `:1593` `insert_frame_row`, `:1421-1543` the panicking `insert_frame_event*` writers (unchanged), `:1651` `insert_routed_frame_correlated`, `:616` `FrameRowWrite`, `:775-800` `transparency_log_apply_completion` and its immutability trigger (the model for the claim table), the permanent delegation claim beside the insert at `:1815-1830`: where append-once and its table go; new methods in a new module so the file takes dispatch only.
- `crates/maos-iac/src/adapter/transparency_log/rotation.rs:634` `gate()`, `:647-671` `rotation_due` (`maos_tlog::counted_used_bytes` at `:664`), `:1042` `expire_segments` (journals `audit.segment.expired` at `:1082`, deletes sealed ids): the rotation interplay of K19; the rotation hook `rotation.mid_seal_and_after_expiry` is declared in the sealing path (`rotate_through`, `:752`) behind `maos-iac`'s new `crash-points` feature.
- `crates/maos-tlog/src/store.rs:40` `charge_row`, `:46` `release_row`, `:21` `row_cost` (overhead 8); `crates/maos-tlog/src/schema.rs` (`ROW_OVERHEAD_BYTES`): the E36 counter. `charge_row` returns `StateAbsent` when `tlog_state` does not exist, which is every Host before 36.2-D activation.
- `crates/maos-iac/src/adapter/transparency_log/log_connection.rs:70` `open_log_connection` (registers `maos_tlog_writer()`): the claim table's delete trigger calls it, so every connection that may delete a claim must come from the opener (story 36.2-B migrates the adapter's own opens).
- `crates/maos-bin/src/directed_task.rs:1312` `write_accepted`, `:1299` `write_row`, `:1620` the `TaskHost::write_accepted` impl returning `Ok(())` after the swallowed witness (`let _`), `:359` `AcceptError::Log`: the accept path to change; `:1128` `finish` and `:1201` `orphan_row_within_grace` for the terminal row writers whose append moves to append-once in 43.6.
- `crates/maos-task-store` (43.2 and 43.3): markers, `fail_unstarted` (the first terminal write, added here because K40 needs it; see the notes), the retirement markers and the boot call site in `crates/maos-bin/src/main.rs` (the single boot point of 43.3).
- `crates/maos-iac/src/adapter/redaction.rs:45` `CorpusBackedRedactionPolicy`: the redaction every row passes; `docs/controls/failure-modes.toml` and `xtask/src/check_failure_modes.rs`: the two rows and their families.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#6-seam-c3-the-log
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (log.append_once, log.claim_retirement)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (writer_interlock, rotation_trigger)

## Notes

- 36.2D supplies only the interlock and 36.2A the byte counter; this story builds the append-once API itself.
- Contradiction, proposed ruling (Sofia, 2026-12-25): K40 and the `accept_audit_unavailable` reason need `fail_unstarted`, which the contract assigns to 43.6 (`terminal`). This story adds `fail_unstarted` (the single `WHERE state = accepted` update) and 43.6 adds `terminalize`, the precedence function and the removal of every other route; 43.6's acceptance then covers both updates together.
- Contradiction, proposed ruling: the entry says this story follows 36.2-A and 36.2-D only, but the claim table's delete trigger needs `maos_tlog_writer()` on every connection that touches it, which story 36.2-B (opener migration) provides and 36.2-D chains behind. The dependency is transitive and holds; the branch used for refinement has 36.2-A and 36.2-C only, so a builder starts after the E36 stories are merged.
- Contradiction, proposed ruling: the epic says a Host that is not activated has no `store_bytes`. A `maos run` one-shot never activates (story 36.2-D ruling) and serves no directed tasks; for a serving Host that has not yet activated, claims are not counted and the page-count trigger sees them as it sees the log today (a few bytes per task). The story states this and tests both cases.
- The `crash-points` feature must reach `maos-iac` for the rotation hook; the evaluator finds a hook only in a file that names `crash-points`, so the hook and a `#[cfg(feature = "crash-points")]` marker share a file.
- Open assumption: the append-once transaction's lock sequence (gate, then `IMMEDIATE`) is compatible with the adapter's fair mutex discipline; the lock-order test is the proof, not this note.
