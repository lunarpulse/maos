---
id: 6
type: story
title: "A task ends once, by one rule, for its current attempt, and is read from one place"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R7]
okrs: [OKR-7]
invariants: [INV-5, INV-7]
context: [crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/a2a_view.rs, crates/maos-bin/src/native_task.rs, crates/maos-iac/src/adapter/redaction.rs, crates/maos-bin/tests/native_task_22_8.rs]
after: [5]
refined: true
hitl: false
risk: high
---

# A task ends once, by one rule, for its current attempt, and is read from one place

## Description

Makes a task end once, by one rule, for its current attempt, and be read from one place. `terminalize` is a conditional store update from `running` that names the current attempt id, refuses a task being erased, writes state, reason, halt, the sealed redacted caller-facing result, the attempt end, `terminal_logged = 0`, `replay_until_ns` and the ledger code in one transaction, and gives a later caller the existing outcome or `StaleAttempt`. One pure precedence function (halted over completed over orphaned over failed) decides the outcome from the evidence in memory at commit time. `publish` reads the committed row and does nothing the second time; the terminal audit row follows by append-once for every terminal state. GET, A2A `tasks/get`, `list_for_peer`, `replay_of` and the pump all read `TaskStore::view`, and `TaskState::Interrupted` leaves the code, so a peer is never told a recovering task failed.

## Requirements

- **R7 (43.6; OKR-7):** When a task ends, one store commit conditional on the current attempt shall record its outcome by a stated precedence of halt, answer, orphan and failure, publication shall be idempotent, the stored result shall be the redacted caller-facing text, and every read shall come through one path.

## Acceptance from the design

- **Two updates, no other route.** `fail_unstarted(task_id, reason)` (added in 43.4) is `WHERE state = accepted`; `terminalize(task_id, attempt_id, proposal)` is `WHERE state = running AND current_attempt = :attempt_id AND erasing = 0` and returns `Won`, `AlreadyTerminal(existing)` or `StaleAttempt`. Every other writer of terminal state in `directed_task.rs` is removed.
- **One transaction.** The terminal commit writes state, reason, halt, the sealed result, the attempt end, `terminal_logged = 0`, `replay_until_ns` (the terminal time plus the replay window) and the ledger terminal code together; request text is nulled in it.
- **Precedence.** One pure function: a halt recorded on the target since the attempt began wins; else the answer the runner returned in this process; else the orphan row for the attempt; else the runner's typed failure. It runs once, on the evidence in memory. A reply and a halt in the same turn commit `halted` and the answer is not exposed.
- **Stored result.** The sealed result is exactly the caller-facing text: the runner's answer passed through the log's `CorpusBackedRedactionPolicy`, exposed from `maos-iac`; the raw answer is never stored. A peer task whose redaction cannot be applied reads `reply_unavailable` as today.
- **Publication.** `publish(task_id)` reads the committed row, refreshes caches and wakes waiters; a second call changes nothing. The terminal audit row `task.<id>:<state>` follows through append-once for every terminal state including `completed`, then `terminal_logged = 1`.
- **Fence.** A failed terminal commit, fsync or `synchronous` check fences the store and leaves the task `running` (typed `task_store_fenced`).
- **One read path.** `TaskStore::view` is the only reader for `GET /v1/tasks/{id}`, A2A `tasks/get`, `list_for_peer`, `replay_of` and the pump. `TaskHost::read_back`, `reply_result`, `find_key` and the log read-back functions are removed except the import scan of 43.3.
- **Peer view.** `wire_state` maps stored states only; `TaskState::Interrupted` and its arms in `a2a_view.rs` are removed; a non-terminal state is never reported failed; the peer artifact receives only the stored redacted text; `a2a_view.rs:80-89` is the only place that text reaches a peer.
- **Caller visibility.** From outside the process no caller sees a terminal answer before the terminal commit, and an answer already seen survives a restart unchanged (K12, K15, K17).
- **Stop.** A stop during shutdown leaves the task `running`; recovery classifies it. A kill before the terminal commit never restarts as `completed`.
- **Claim retirement, graded.** The hook declared in 43.4 is graded here: a kill after each retirement step leaves a task that reads as before, and a day-eight reboot is healthy (K36).
- **Control and trace.** `task_terminal` (`closed`; fault test `task_terminal::second_terminal_is_refused_and_published_once`) is added; terminal, publish and view emitters and map rows are added. The old reply row still holds the answer until 43.7.

- **Annotations outside the terminal rule (E39 ask).** Two tables, `task_halt_resolution` and `task_outside_word`, with `record_halt_resolution(halt_id, resolution)` and `settle_outside_word(task_id, word)` (insert-if-absent, `Won` or `Existing`, a failed settle an error, terminal and `terminal_logged = 1` required, only E39's closed words), and `TaskView` fields `attempts_started`, `dispatches_possible`, `halt_resolution`, `outside_word`. `terminalize`, `fail_unstarted`, the precedence function, `publish` and the ledger code never read or write them; `halted` stays terminal; `terminal_logged` is 0 at every terminal commit and a terminal row that failed to append is retried on the registry's idle tick. Planted red: a mutant that lets a word or a resolution change `state`, `reason` or `terminal_logged`.

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.6): `reply.after_reply_row` (kill, after the reply row is appended, before the terminal commit), `terminal.before_commit` (kill, inside the terminal transaction before COMMIT, with the reply and any halt in memory), `terminal.sync_fault` (fault, an injected error from the `synchronous` check after the terminal transaction), `terminal.after_commit` (kill, after the terminal transaction is durable and before the terminal audit row), `audit.terminal_row.after_commit` (kill, after the append-once transaction for event kind `terminal` committed and before `terminal_logged` is set; armed with `event=terminal`), `publish.after_marker` (kill, after `terminal_logged` is set and before `publish` runs) and `terminal.stale_attempt` (an input point: no source hook; the harness delivers a late wire reply or calls `terminalize` naming a superseded attempt). `claims.retirement_step` was declared in 43.4.

Frozen cases this story turns green: **K14** (terminal fault; `completed` or `failed:interrupted_effect_unknown`, 1 delivery, typed fence), **K15** in its three variants (`completed`, `halted`, `failed:dispatch_refused`; the same outcome before and after the kill, no execution after restart), **K16** (`completed`), **K17** (`completed`, one terminal seen by peers) and **K36** in its three variants (`after_step_1`, `after_step_2`, `after_step_3`; `completed`, 1). K12, K13 and K34 use hooks and inputs of this story and are graded in 43.8, where recovery exists.

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-7` (no drift from the objectives)
- Must not change: What a caller sees: the answer text a client or peer reads is the redacted text it receives today; only the source changes.
- Must not change: A task's state vocabulary: `completed`, `failed` with a typed reason, `halted`, `orphaned`; `queued` and `running` for non-terminal; `interrupted` is never stored or shown.
- Must not change: Halt semantics: a kernel halt still wins over a reply (`finish` today, `directed_task.rs:1139`); this story only moves the decision into the one function.
- Must not change: The frozen fixture, the evaluator and the kernel (`maos-kernel-core` gains no tokei line).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R7 (once) | Two terminal proposals for one attempt (racing threads and sequential) | First wins; the second gets `AlreadyTerminal(existing)`; one publish; one terminal row | Store and host tests. Planted red (mutant `two_terminal_writers`): add a second writer in `finish`: two outcomes and the test fails |
| Req R7 (precedence) | Reply and halt in one turn; orphan row only; failure only; reply only | `halted`, `orphaned`, `failed:<reason>`, `completed`; with halt the answer is not exposed | Table test of the pure function. Planted red: swap halt and reply: the first case flips and the test fails |
| Req R7 (stale attempt, K34 input) | Attempt 2 running; a late wire reply and a `terminalize` naming attempt 1 | Both refused (mailbox refuses the reply, store returns `StaleAttempt`); only attempt 2 finishes | Test (the graded K34 runs in 43.8). Planted red (mutant `stale_attempt_terminalizes`): drop the `current_attempt` condition: attempt 1 finishes the task and the test fails |
| Req R7 (K15) | Kill after the terminal commit in each variant; restart | Same outcome as before the kill; the terminal row appended once; no execution | Graded `k15_*`. Planted red: re-run on restart: a delivery is counted and the test fails |
| Req R7 (K14 fence) | Inject a sync fault at the terminal commit | Typed fence; task stays `running`; nothing finishes; after clearing the fence the task reads what committed | Graded `k14_*`. Planted red: report success on a faulted commit: the test fails |
| Req R7 (K16, K17) | Kill after the terminal row (marker not set) and after the marker (before publish) | `AlreadyExists`, marker set, one row; one publish, peers see one terminal state | Graded `k16_*`, `k17_*`. Planted red: publish twice: a second wake is observed and the test fails |
| Req R7 (K36) | Kill after each retirement step; day-eight reboot | Task reads as before; healthy boot | Graded `k36_*` (three variants). Planted red: fence on `claims_retiring`: the reboot fences and the test fails |
| Req R7 (no early answer) | Poll the door and an A2A client from another process through the turn, kill after the reply row, restart | No terminal answer before the terminal commit; an answer seen once is the same after restart | External observer test (K12, K15, K17 assertions). Planted red: expose the reply before the commit: the observer sees it and the test fails |
| Req R7 (peer text) | A2A peer task completing; one whose redaction fails | The peer artifact holds the redacted text only; the failure reads `reply_unavailable` | `a2a_listener_23_5` and a new test. Planted red: copy the raw answer into the artifact: a secret sentinel appears and the test fails |
| Req R7 (one read path) | Grep and tests for any other reader of a task's state or result; GET and A2A before and after restart | Only `TaskStore::view`; identical records before and after a restart; a recovering task reads queued or running to a peer, never failed | Source check plus parity test. Planted red: read the log in `read_back`: the source check fails |
| Req R7 (never started) | Never-started task with no runner; one that needs an assertion | Both fail through `fail_unstarted`, no attempt row | Test. Planted red: insert an attempt row to fail it: the assertion on the attempt table fails |
| Control | `cargo xtask check-failure-modes` | `task_terminal` is `closed` with an existing test | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the graded `task_crash` tests K14, K15 (three variants), K16, K17 and K36 and see the same outcome before and after each kill with no re-execution; propose a second terminal outcome and a stale-attempt terminal and see both refused; read a task through GET and the A2A view before and after a restart and see the same record, with no terminal answer visible before the commit.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/directed_task.rs:1128` `finish` (a kernel halt wins even when the Spirit replied, `:1139-1149`; a task with no answer writes its terminal row before `publish`, `:1215-1232`), `:1201` `orphan_row_within_grace`, `:1299` `write_row`, `:1506` `read_back` (terminal row, then reply row, then orphan row, else `interrupted`, `:1528`, `:1545`), `:118-150` `TaskState` (`Interrupted` at `:125`), `:700` and `:802` `unwrap_or(TaskState::Interrupted)`, `:1220`: the code that becomes one function and one reader.
- `crates/maos-bin/src/a2a_view.rs:62-75` `wire_state` (maps `Interrupted` to failed), `:76-79` `is_terminal`, `:80-95` `task_view` (artifact from `record.result` only for a completed task), `crates/maos-bin/src/a2a_listener.rs:796-836` blocking send: the peer side.
- `crates/maos-bin/src/native_task.rs:262-282` the reply row `{TaskComplete:{result}}` and its journaling before return; `:299-330` runners: the answer reaches the pump only (the row stops carrying it in 43.7).
- `crates/maos-kernel-core/src/halt/mod.rs:417` `halt_metadata_for_spirit` (memory only): the halt evidence source; `crates/maos-iac/src/adapter/redaction.rs:45` `CorpusBackedRedactionPolicy`, `:160` `redact_free_text`: the policy exposed from `maos-iac` for the stored result.
- `crates/maos-iac/src/adapter/mailbox.rs:280-300` `validate`: the wire-side refusal of another attempt's reply.
- `crates/maos-task-store` (`terminalize`, `view`, `fail_unstarted`, `replay_until_ns`, ledger) and the append-once API of 43.4.
- `crates/maos-bin/tests/native_task_22_8.rs`, `crates/maos-bin/tests/a2a_listener_23_5.rs`: tests that read the old shapes and must be migrated.
- `docs/controls/failure-modes.toml`: `task_terminal`.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#7-seam-c4-attempts-delivery-and-the-terminal-commit
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (terminal)

## Notes

- A halt held only in the in-memory registry is lost across a kill; the task then reads failed, never completed. Halt durability belongs to E42.
- A halt held only in the in-memory registry is lost across a kill; the task then reads `failed`, never `completed` (E42 owns halt durability). Stated in the claim rows this story touches.
- Contradiction, proposed ruling (Sofia, 2026-12-25): the design cites the halt registry at `halt/mod.rs:101-110`; the function is at `crates/maos-kernel-core/src/halt/mod.rs:417` in this tree.
- Contradiction, proposed ruling: `fail_unstarted` is built in 43.4 (K40 needs it); this story owns the rule that no other terminal route exists and the single registry of terminal writers.
- Assumption: K13's expectation (`failed:interrupted_effect_unknown` for an unsafe operator turn killed with reply and halt in memory) follows from recovery never producing `completed`; it is graded in 43.8.
- Open assumption: exposing `CorpusBackedRedactionPolicy` from `maos-iac` to `maos-bin` is additive and needs no kernel edit (`maos_kernel_core::iac` re-exports the adapter); if it does need one the story offsets it (ADR-069 ruling).
