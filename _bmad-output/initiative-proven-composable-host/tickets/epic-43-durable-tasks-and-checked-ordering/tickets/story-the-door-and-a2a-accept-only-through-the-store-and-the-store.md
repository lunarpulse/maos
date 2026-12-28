---
id: 3
type: story
title: "The door and A2A accept only through the store, and the store opens once at start"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R4]
okrs: [OKR-7, OKR-1]
invariants: [INV-5, INV-6, INV-10]
context: [crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/operator_door.rs, crates/maos-bin/src/a2a_authority.rs, crates/maos-bin/src/a2a_listener.rs, crates/maos-bin/src/a2a_view.rs, crates/maos-bin/src/main.rs, crates/maos-bin/tests/a2a_listener_23_5.rs]
after: [2]
refined: true
hitl: false
risk: high
---

# The door and A2A accept only through the store, and the store opens once at start

## Description

Cuts production intake over to the store. `DirectedTasks::accept_as` calls the store; the in-memory key map, the per-task live record, the finished queue and the accepted flag go, and queues hold ids. The door and A2A peers accept only through the store, which checks the request fingerprint inside its transaction, returns the original task, operation id and replay window to an identical retry and a typed conflict to a changed one. The store opens, imports legacy tasks and keys and builds the registry at one boot point before the door, installed-manifest and native conditions, so the sites that register runners only register. Until story 43.8 lands, boot requeues accepted tasks and fails any task left running as `interrupted_effect_unknown`. The graded cases K01, K02, K07, K20 and K23 turn green here.

## Requirements

- **R4 (43.3; AD-9):** When the door or an A2A peer submits a task, the Host shall accept it only through the store, check the request fingerprint inside the accept transaction, return the original task and original operation id on an identical retry, refuse a changed request as a typed conflict, import legacy keys and results, and detect tasks an older binary accepted afterwards.

## Acceptance from the design

- **One accept path.** `DirectedTasks::accept_as` (door and peer) calls `TaskStore::accept`. `Inner.keys`, the `Live` record, `Inner.finished` and `Live.accepted` are removed; the pump queues hold task ids and read the record from the store. `requires_assertion` and `class_id` are persisted at accept; `class_id` is `installed.<spirit>`, `native.mira.operator_turn` or the native peer classes, decided from the input.
- **Door.** `admit` writes its decision row and no longer looks up a replay for `ask`. The ask handler calls `accept_admitted` with the operation id. An identical retry returns the original task id, the original operation id and the replay window; a retry with changed text is a typed conflict and is never answered from a replay.
- **Receipt.** `replayed_ask` reconciles the completion receipt by the original operation id (`operator.ask.<id>:completed`). If the original operation is still appending, the answer is the existing retryable `ask_receipt_pending`. If it is not pending and never wrote its row (the daemon died), the retry succeeds through its own completion row, which names the original operation; `ReceiptMissing` stays only for the retry's own failed row write. New completion rows carry no replay-key hash as `correlation_id`.
- **Window.** A live task's key mapping never expires; `replay_until_ns` starts at the terminal commit (`[host.tasks].replay_window_days`, absent means 7). The window is published in the ask answer, on `GET /v1/tasks/{id}`, in the A2A task view metadata (a field chosen from `a2a_view.rs`) and in the claim rows. The Host refuses a configuration whose replay window exceeds `result_retention_days` (absent means 30).
- **A2A.** `accept_peer` uses the scope `(a2a, peer, spirit, messageId)` with the same fingerprint rule; consent, quotas and the rule that a peer task carries no assertion are unchanged. A changed body under a known message id maps to `A2aError::InvalidParams` in `accept_error` (which sends everything but queue-full to `Internal` today), not `Internal`.
- **Open once.** The Host opens the store, runs the legacy import and builds the registry at one point in boot, before the door-and-installed condition and before the native registration, whether or not a door, installed manifests or a native runner exist. Both existing sites call only `register` on the one registry. Intake opens after the import.
- **Interim boot rule (until 43.8).** At boot, accepted tasks that never started are requeued; a task left `running` is failed `interrupted_effect_unknown`; nothing is re-delivered after a dispatch. 43.8 replaces this rule.
- **Legacy import.** On first start the store is created, `store_id` is written to the sidecar marker file, and the live log is scanned once for `task.<id>:accepted` rows. Each becomes a task row: terminal state by the old rule (terminal row, else reply row, else orphan row), else `failed` `legacy_interrupted`; retained results are copied into `sealed_result`; retained door key rows become `idem` rows with the legacy digest and no fingerprint (a retry under such a key replays with the fingerprint unchecked until `cutover_ns` plus the window); keys rotated away are not imported. The log keeps its historic rows. A kill mid-import repeats safely (rows insert by task id).
- **Old writer.** Every boot scans forward from `meta.log_high_water_rowid`; an accepted row whose id is not in the ledger is imported with its surviving legacy outcome or failed `legacy_interrupted`, and reported as `legacy_writer_detected`. A row that rotated away before the upgrade is never seen and is disclosed.
- **Fences.** A sidecar marker naming a store that is not there fences the boot (never creates an empty store); an unreadable store refuses the ask and queues nothing (`task_store_unavailable`); a fenced store gives `task_store_fenced`.
- **Single writer of key records.** A check (a test over the source or an xtask rule) fails on a second writer of door key records or peer message-id maps outside the store.
- **Control and rows.** `task_idempotency` (`closed`, fault test `task_intake::changed_request_conflicts_and_unreadable_refuses`) is added to `failure-modes.toml`; the `RELEASE-HOLDS.md` rows B5 and B6 and the hole 6 and 7 rows are edited for the published window, the unkeyed-retry limit, the legacy-key limit and the disclosed old-binary detection limit (the holes close only in 43.9).
- **Trace.** The intake emits the accept and replay events of `maos.task-trace.v1` and the transition map gains the rows.

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.3): `accept.after_store_commit` (kind `kill`, after the accept transaction is durable and before any audit row), `accept.after_response` (kind `kill`, after the acknowledgement is written to the caller and before the enqueue wakes the pump, so no attempt exists) and `migrate.mid_import` (kind `kill`, after the first legacy task is imported and before the second). Each is a quoted name on a non-comment line of a `src` file that names the `crash-points` feature, and prints `crash-point <name>`. The hooks of 43.2 (`task_store.accept.before_commit`, `task_store.commit.sync_fault`) must be reachable through the Host build.

Frozen cases this story turns green on a graded run (the harness test module is `task_crash` in `crates/maos-bin/tests/task_crash/`): **K01** (point `task_store.accept.before_commit`; `completed`, 1 delivery; the retried request is the task), **K02** (point `task_store.commit.sync_fault`; `completed` optional, no acknowledgement, typed `task_store_fenced`, nothing runs while fenced, open refused until the fence is cleared; frozen label 43.2, graded run here by Main's 2026-12-25 ruling), **K07** (`accept.after_response`; `completed`, 1), **K20** (`accept.after_store_commit` with two identical keyed requests; `completed`, 1, one task per scoped key) and **K23** (`migrate.mid_import`; `l1` `completed` with 1 delivery, `l2` `failed:legacy_interrupted` with 0). The interim boot rule is what makes K07 and K20 reach `completed` before recovery exists. K03 to K06 need the acceptance row and are 43.4's.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-6` (no gaps in implementation), `INV-10` (compatibility)
- Must not change: What a client sees today: the ask answer, `GET /v1/tasks/{id}` and A2A responses keep their shapes; the window and operation id are added fields.
- Must not change: Log rows already written and every historic row shape: the import reads them and rewrites none; no new row carries the replay-key hash.
- Must not change: Consent, quotas, assertion verification and the rule that a peer task carries no assertion.
- Must not change: The frozen fixture and the evaluator; the kernel (`maos-kernel-core` gains no tokei line).
- Must not change: Not built here: the acceptance append and its claims (43.4), attempts and the dispatch marker (43.5), the terminal authority (43.6), content-free rows (43.7), recovery (43.8).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R4 (conflict) | `ask` with key K and text A, then K with text B; A2A `messageId` M with body A, then body B | Door: typed conflict, never a replay of A. A2A: `InvalidParams`, not `Internal` | Hermetic tests over the door and `a2a_listener_23_5`. Planted red: look up the replay before the fingerprint check (the old `admit` order): B is answered with A's result and the test fails |
| Req R4 (identical retry) | Identical retry of a completed task; of a task still running on day eight (simulated clock) | Original task id, original operation id and the window are returned; the running task is the original | Door test with an injected clock. Planted red: expire a live task's mapping at the window: day eight creates a second task and the test fails |
| Req R4 (receipt) | Kill after the accept transaction but before the first completion row; retry | The retry succeeds and its own completion row names the original operation; a still-pending original gives `ask_receipt_pending` | Fault test with `accept.after_store_commit`. Planted red: keep `ReceiptMissing` for this case: the retry fails permanently and the test fails |
| Req R4 (no key hash) | Scan every new log row after asks with keys | No row holds the replay-key hash as correlation or elsewhere | Row scan. Planted red: leave the key hash in the completion row: the scan finds it |
| Req R4 (open once) | Boot an installed-only, a native-only and a no-door Host | The registry exists in each; the store is open in the installed-only and the native-only Host, and a no-door Host (no operator door, no A2A listener) opens none (amended 2026-12-25: a root that opened the store for nothing held its exclusive lifetime lock and took intake from the daemon of the same home, review finding 1); the two register sites only register | Boot tests. Planted red: open the store in every root: the no-door boot has a store and the test fails (amended 2026-12-25) |
| Req R4 (legacy) | A log written by the previous binary with a completed, an interrupted and a rotated-away key; import; kill mid-import and repeat | Completed keeps its result, the interrupted one is `failed:legacy_interrupted`, the rotated-away key does not replay; a legacy key replays with the fingerprint unchecked; the repeat imports nothing twice | Import tests (K23). Planted red: import by insert-or-replace without task id: a duplicate appears and the test fails |
| Req R4 (old writer) | After cutover append an `accepted` row with the old code path (a planted second writer); restart | `legacy_writer_detected` reported, the task imported by its surviving outcome or failed `legacy_interrupted`; a row that rotated away is not seen | Test with a planted old writer. Planted red: skip the forward scan: the task stays unknown and the test fails |
| Req R4 (fences) | A sidecar marker with no store; an unreadable store; a fenced store | Boot fences; the ask refuses and queues nothing; `task_store_fenced` is typed | Fault tests. Planted red: create an empty store on a missing one: the marker test fails |
| Req R4 (single writer) | Plant a second writer of key records in a Host source file | The check fails naming file and function | Source check with the planted edit restored. Planted red is the check itself |
| Frozen K01, K02 | Graded run of the evaluator over the Host built with `crash-points` | Both reach their permitted outcome sets by ledger ids; K02 shows the fence and nothing running while fenced | `crates/maos-bin/tests/task_crash/` plus `task_crash_eval --mode grade`. Planted red: report a delivery that did not occur: the evaluator fails by name |
| Frozen K07, K20, K23 | Same graded run | K07 `completed` with the terminal state readable on GET after restart; K20 one task per scoped key and both callers the same id; K23 `l1` completed and `l2` `failed:legacy_interrupted` | Same. Planted red: requeue nothing at boot: K07 and K20 stay non-terminal and the evaluator fails |
| Interim rule | Kill with a task `running`, restart | `failed:interrupted_effect_unknown`; never redelivered; an accepted-never-started task runs once | Boot test. Planted red: requeue a `running` task: a second delivery is counted and the test fails |
| Control and holds | `cargo xtask check-failure-modes`; read the edited `RELEASE-HOLDS.md` rows | `task_idempotency` is `closed` with an existing test; the rows state the window and the stated limits | Gate run and text test. Planted red: delete the window sentence: the text test fails |

Verify: Run the door and A2A intake tests and see a changed retry refused as a conflict (`InvalidParams` for A2A), an identical retry return the original task, operation id and window, and a day-eight retry of a running task return the original; run the graded `task_crash` cases K01, K02, K07, K20 and K23 against the `crash-points` build and see each reach its permitted outcome set; boot installed-only, native-only and no-door Hosts and see the store open in each.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, HEAD `9abd128b`, story 43.0 built) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/directed_task.rs:389-399` `Live` (record, text, assertion, `key_hash`, `accepted`: removed), `:407-414` `Inner` (`tasks`, `finished` at `:412`, `keys` at `:413`: removed), `:359` `AcceptError` (gains `Conflict`, `StoreFenced`, `StoreUnavailable`, `SealUnavailable`), `:470` `new`, `:518` `register`, `:617` `accept`, `:640` `accept_admitted`, `:665` `replay_of`, `:711` `accept_peer` (message id in memory at `:743-760`), `:728` `accept_as`: the one path; `:323` `ask_replay_key` (the legacy digest, import only).
- `directed_task.rs:272-316` `TaskHost` (`write_accepted`, `reply_result`, `find_key`, `find_key_receipt`, `write_key`, `read_back`), `:1299` `write_row`, `:1312` `write_accepted`, `:1387` `reply_result`, `:1409` `find_key`, `:1433` `write_key`, `:1464` `find_key_receipt`, `:1506` `read_back`, `:1573` `KernelTaskHost::new`, `:1620-1667` its `TaskHost` impl: the legacy readers kept only for the import scan; `:118-150` `TaskState` (`Interrupted` stays until 43.6); `:1012` `pump` (reads the record from the store), `:1128` `finish`.
- `crates/maos-bin/src/operator_door.rs:3508` the `accept_admitted` call, `:3529` the `replayed` arm, `:3745` `replayed_ask` (`ask_receipt_pending`, `ReceiptMissing` at `:3778`), `:3775` and `:3804` `replay_of` calls, `:3845` `admit`, `:4068` the replay key as correlation, `:4119-4160` the completion row, `:4214` `ReceiptMissing`: the intake changes.
- `crates/maos-bin/src/a2a_authority.rs:180` `accept_peer(&auth.peer, &auth.spirit, text, message_id)`, `crates/maos-bin/src/a2a_listener.rs:760-765` `accept_error`, `crates/maos-a2a-http/src/error.rs:14` `A2aError::InvalidParams` (exists; code -32602), `crates/maos-bin/src/a2a_view.rs:62-75` `wire_state`, `:80-95` `task_view`: the peer side and the field that carries the window.
- `crates/maos-bin/src/main.rs:5279` the first `DirectedTasks::new` (inside the `operator_door_port` and non-empty `installed_manifests` condition at `:5277`), `:7368` the native one, `:3978` `directed_tasks` declaration: the two sites and the single boot point before them.
- `crates/maos-bin/tests/a2a_listener_23_5.rs`, `crates/maos-bin/tests/task_crash_baseline_43_0.rs` (how today's Host is booted and killed; the graded suite reuses its support in `tests/harness/registry_20_1.rs`): tests to update and extend; new `crates/maos-bin/tests/task_crash/` for K01, K02, K07, K20, K23.
- `crates/maos-eval/src/task_crash/kill.rs`, `evaluate.rs:174` `hooks_declared_in`, `crates/maos-eval/src/bin/task_crash_eval.rs`: the harness and grader; `crates/maos-eval/fixtures/task-crash-v1/cases.json` entries K01, K02, K07, K20, K23: read only.
- `crates/maos-task-store` (story 43.2): `accept`, `view`, `import_legacy`, the marker and fence API this story calls.
- `RELEASE-HOLDS.md` row B6 (the `TaskAssign` row holds the text), hole 6 and 7 rows; `docs/controls/failure-modes.toml`: the rows to edit.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#5-seam-c2-intake-and-migration
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (intake, identities, store.late_retry)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-9)

## Notes

- Moves the production cutover here; the independent witness for holes 6 and 7 is 43.9.
- Ruling (Main, 2026-12-25): 43.2 declares the hooks and proves the fence in crate tests; the graded K01 and K02 run in this story. K02 keeps its frozen label 43.2 and its `case_owner` entry (annotated); the architect's move of K02 to 43.3 is not applied.
- Decision (architect, 2026-12-25): graded tests live in `crates/maos-bin/tests/task_crash/`, module `task_crash` (the `maos-eval` to `maos-bin` edge would be a cycle).
- Proposed ruling stands: K01 and K02 are graded here but their hooks are declared by 43.2; the evaluator needs every point of a graded case reachable, so 43.3 builds the Host with the 43.2 crate's `crash-points` feature wired through `maos-bin`.
- Contradiction, proposed ruling: the design (section 5) says intake opens after recovery pass 1, but pass 1 is built in 43.8. The contract's interim rule covers the gap: requeue accepted, fail running as `interrupted_effect_unknown`. It changes today's behaviour (a restarted task reads `interrupted` and is never delivered again, `directed_task.rs:15`); this story states the change in the claim rows and the run guide.
- Contradiction, proposed ruling: the design names the registry `TaskRegistry`; in code it is `DirectedTasks`. The story uses the code's name and keeps `boot_complete` for 43.8.
- Open assumption: the A2A task view has a metadata field that can carry the window without breaking the v1.0 wire shape; the story chooses it from `a2a_view.rs` and tests `a2a_listener_23_5` unchanged for existing fields.
- Open assumption: the live log can be scanned for `task.<id>:accepted` rows by intent cheaply enough at boot; if not, the import needs an index or a bounded scan, which is a design question for the architect.
- Limits kept, not fixed (epic, boundaries): an unkeyed retry after a lost acknowledgement can create a second task; keys rotated away are lost; an older binary is not prevented from running. Each is in the claim rows this story edits.
- Decision (Amelia, 2026-12-25): the ask handler no longer enqueues; `accept_admitted` commits and journals, and the door calls `DirectedTasks::release` after it hands the answer to the response channel (`accept.after_response` fires just before). `completion_tx.send` is the nearest point the door owns; the bytes reach the socket in `maos-control`, which this story does not touch, so K07's "acknowledgement written" is approximated by "handed over". Tighten it by a post-write callback in `maos-control` if the graded run shows an unacknowledged K07.
- Decision (Amelia, 2026-12-25): a store that cannot open does not stop the Host: `TaskStoreState::Refused` carries the typed code and every ask answers it and queues nothing; the sidecar-marker fence returns `task_store_fenced` the same way. Legacy import reads the log with `TaskLog::legacy_scan` (a paged scan of telemetry rows from the stored rowid; no index added), so the cost is one pass at first start and a forward pass afterwards.
- Decision (Amelia, 2026-12-25): class ids are decided by `TaskRunner::class_id`: `installed.<spirit>`, `native.mira.operator_turn` and, for a peer turn of Mira, `native.mira.peer_turn` (not `peer_signal`: the peer turn may call inference, so no replay class may list it).
