---
title: 'pch/43.3 The door and A2A accept only through the store, and the store opens once at start'
type: feature
ticket: 3
created: '2026-12-25'
status: in-review
baseline_revision: '9abd128b'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-the-door-and-a2a-accept-only-through-the-store-and-the-store.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-bin/src/directed_task.rs
  - crates/maos-bin/tests/task_crash/main.rs
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R4 (epic); INV-5, INV-6, INV-10; AD-9; the frozen cases K01, K02, K07, K20 and K23.

**Problem:** The door and A2A peers accept a task into memory and the log: an idempotency key is not crash-safe between the accept row and delivery, a peer's `messageId` is remembered in memory only, and the store of story 43.2 has no caller.

**Approach:** `DirectedTasks::accept_as` is the one accept path and calls `TaskStore::accept`; the in-memory key map, the per-task live record, the finished queue and the accepted flag are removed and the pump queues hold ids. An identical retry returns the original task, operation id and replay window; a changed request is a typed conflict (`InvalidParams` for A2A). The Host opens the store, imports the legacy tasks and keys and builds the registry at one boot point before the door-and-installed condition and the native registration. Until story 43.8 lands, boot requeues accepted tasks and fails a task left running as `interrupted_effect_unknown`. The graded harness (`crates/maos-bin/tests/task_crash/`) runs the frozen cases over a real Host built with `crash-points`.

## Boundaries & Constraints

**Always:** What a client sees today keeps its shape; the window and the operation id are added fields. Log rows already written are only read. No new row carries the replay-key hash. Consent, quotas, assertion verification and the rule that a peer task carries no assertion are unchanged. A store that cannot open does not stop the Host: every ask answers the typed code and queues nothing. Deliveries in a graded run are counted at the receiving end of the Host's delivery, never from log rows.

**Never:** Change the frozen fixture, the evaluator's frozen reading of it, `maos-kernel-core`, or build here the acceptance append and its claims (43.4), attempts (43.5), the terminal authority (43.6), content-free rows (43.7) or recovery (43.8).

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| I1 | Changed retry | key K text A then B; A2A messageId M body A then B | door: typed conflict; A2A: `InvalidParams` | never a replay of A |
| I2 | Identical retry | same key and text, task done or still running | original id, operation id and window | none |
| I3 | Kill after the store commit, before any row (K20) | two identical keyed asks | one task; both callers, retrying, get the same id | the retry succeeds through its own completion row |
| I4 | Acknowledged and killed before the pump (K07) | `accept.after_response` | the task runs once after restart; terminal state readable | none |
| I5 | Kill before COMMIT (K01) / injected sync fault (K02) | `crash-points` Host | no task and the retry is a first request / typed `task_store_fenced`, nothing runs, open refused until the fence is cleared | operator clears the fence |
| I6 | Legacy log | accept rows, reply rows, door key rows from an older binary | each imported by its surviving outcome, else `failed:legacy_interrupted`; a rotated key does not replay | a repeat imports nothing twice |
| I7 | An older binary accepts after the cutover | a planted second writer | `legacy_writer_detected` at the next start | imported or failed `legacy_interrupted` |
| I8 | Store unavailable | marker with no store, unreadable store, fence | asks refused with the typed code, nothing queued, no empty store created | typed |
| I9 | Restart with tasks in flight | a task `running`, one `accepted` | running: `failed:interrupted_effect_unknown`, never redelivered; accepted: queued and run once | interim rule until 43.8 |

</frozen-after-approval>

## Code Map

Edited: `crates/maos-bin/src/directed_task.rs` (the one accept path, `TaskLog::legacy_scan`, `release`, `closed_reason`), `operator_door.rs` (admission without replay lookup, `accept_admitted`, the receipt rule, `accept.after_response`), `a2a_authority.rs`, `a2a_listener.rs`, `a2a_view.rs` (window metadata, `InvalidParams`), `main.rs` (one boot point), `spirit_session.rs` (`task-delivery` line under `crash-points`), `lib.rs`, `Cargo.toml`, `env_contract.rs` (`MAOS_CRASH_POINT`, harness-only), `docs/maos.dev/run-maos.md` (what a restart does), `RELEASE-HOLDS.md`, `docs/controls/failure-modes.toml` (`task_idempotency`), `crates/maos-eval/src/task_crash/evaluate.rs` and `src/bin/task_crash_eval.rs` (`--only`, a subset run). New: `task_boot.rs`, `crash_points.rs`, `tests/support/task_crash_host.rs` (the shared Host), `tests/task_crash/` (`main.rs`, `graded.rs`, `cases/k01.rs`, `k02.rs`, `k07.rs`, `k20.rs`), `task_intake_43_3.rs`, `task_import_43_3.rs`, `task_single_writer_43_3.rs`.

## Tasks & Acceptance

- [x] One accept path, conflicts, replay by the original operation, window, legacy import and old-writer detection, one boot point, interim boot rule, fences.
- [x] Migrated tests (`a2a_authority`, `a2a_listener`, `native_task`, `task_registry`, `operator_*`, `assertion_scope`, `a2a_view`, `cohort_daemon_smoke`, `root_shutdown_unload`, `directed_task_22_4`: 11 passed in the last run).
- [x] Graded harness for K01, K02, K07 and K20 over a real Host: arming by `MAOS_CRASH_POINT`, stdout capture, announce wait, a kill point is SIGKILLed and a fault point never is, the ledger read from the dead Host's store (`ledger_at_kill`) and again after the restart, deliveries from `task-delivery` lines, evidence files with digests. One test (`--ignored`, 22 s) writes `results.json` and `report.json` under the cargo tmp directory and asserts a graded `pass` of the four.
- [x] Planted reds: the evaluator fails a delivery that did not occur (by name: `deliveries-mismatch`, `attempts-mismatch`), and a Host that requeues nothing at boot fails K02 and K07 (`committed-without-outcome`, `deliveries-mismatch`).
- [x] The run guide says what a restart does now.
- [ ] **K23 is not graded.** Its frozen `l1` has one delivery, made by the previous binary; no runner of this Host can count a delivery that happened before it ran, so a graded run (`delivery_count_source = runner`) cannot show it as frozen. The import itself is proven by `task_import_43_3`. Needs an architect or Main ruling: count the legacy delivery from the legacy log in a separate field, or move the case's delivery to 0 in a new fixture version.
- [ ] The register digest of the fixture is still `draft`; the command-line grade used the evaluator's own digest (equal to `check-fixture-frozen --print-digest`).
- [ ] Failing suites outside this story, checked against the Dec 23 binaries of the base tree: `spawned_scope_17_3c` (`MAOS_17_2_CGROUP_MODE` unset), `worker_terminal_facts_17_7` (`MAOS_T3_RUNTIME` unset) and the signed test of `wasm_skill_authoring_20_8` (a writable delegated cgroup) fail there with the same message; `eval_halt_18_2` passes in both once the test fixtures are built.

## Implementation Notes

K07's "acknowledged" is the answer handed to the response channel; the harness waits for the caller's `ask` to print the id before it kills, and reports `not_reached` otherwise. The delivery line is printed where the session loop claims the frame for the runner, the last step on the Host side. K20's retries run together and are given one id; the first two asks both die with the Host.

## Plan Change Log

- 2026-12-25: the graded harness was completed in a second session; K23 was stopped on (above).

- 2026-12-26: `closed_reason` now maps only a reason outside the 21-code set; `task_registry_22_4` and `native_task_22_8` pass unchanged. Clippy style warnings in the rewritten code fixed.

- 2026-12-25 (review round, findings 1 to 10 and the emitter half of 12): (1) only a root with an operator door bound or an A2A listener, and no one-shot, opens the store (`main.rs`, `serves_intake`); a daemon waits up to 10 s for the lock (`task_boot::DAEMON_LOCK_WAIT`) and then exits 75 naming `task_store_locked`; proven with real processes in `task_store_lock_43_3`. (2) `DirectedTasks::end_slotless` ends every accepted task whose Spirit never registered `spirit_unloaded` once the last register site has run; `spirit_unloaded` was already in the closed set and in the contract's `reasons_kept`, so neither changed. (3) `register` writes the missing accept row before it queues a task (`TaskHost::accept_row_written`), which fits 43.4: it replaces that call with the claim, so the window is closed for 43.3 and the hold row does not list it. (4) A failed `recover_interim` refuses intake for the run; the pump ends a task that needs an assertion it does not hold `assertion_not_replayable`. (5) `TaskStore::replay_of` (replaces `lookup`) answers an identical retry before the door looks at the Spirit's state, for the same scope and actor only. (6) `task_status` returns the store's code and the route answers 503. (7) `TaskLog::read_back`, `reply_row` and `try_orphan_row` return errors; a failed read stops the import and leaves the mark. (8) BREAKING.md entry and RELEASE-HOLDS B7. (9) Nothing deletes a task row: stated in 43-3.a limit 5 and in `host_tasks.rs`; the contract's `result_retention` line (`contract.yaml:23`) says "deleted this long after the terminal commit", which is true only from story 43.10 on; **not edited, reported to Main**. (10) `SealInvalid` on a head task ends it `dispatch_refused`; holds are logged once per change (`HoldLog`); the door's refusal text and the run guide say a fenced store may hold the committed task and how to clear the fence. (12, emitter) the store emits `replay` (also from `replay_of`) and `store_commit` for an imported task; the door and A2A emit `acknowledge`; the graded harness keeps each case's trace under `traces/` for `check-trace`. Not emitted in 43.3, by agreement with 43.1: `enqueue`, `begin_attempt` and the other events that need the 43.4 marker or an attempt id. Deleted: `TaskStore::lookup`, `TaskStore::replay_window_ns`, the seven `directed_tasks.stop()` blocks in `main.rs`. Kept because tests use them: `DirectedTasks::accept`, the `write_accepted` `Result` with `AcceptError::Log`, and the drop guard (the production log writer panics instead of returning an error).

- 2026-12-25 (closure check N1): only the root the Host file describes (`maos serve`) adopts the tasks an earlier process accepted (`set_adopts_backlog`, so `register` queues none for another root) and ends the slotless ones; any other root leaves them and prints their count (`settle_slotless(false)`). `maos run --once` serves no intake and opens no store. Conservative answer to "may an ad-hoc root run the daemon's queued tasks": no (the contract gives recovery to 43.8 and says nothing for ad-hoc roots). The replay now precedes `resolve_pid` (the scope is formed from the Spirit's name), so an unloaded Spirit answers a retry too; BREAKING item 2 says so. Story row R4 amended for the no-door Host. The `discipline.yml` crash-suite comment names 43.14 (contract `report_subject`).

## Verification

`cargo test -p maos-bin --features crash-points --test task_crash -- --ignored --nocapture`, then `task_crash_eval --mode grade --only K01,K02,K07,K20 --expect-tree-sha256 <digest> --source-root . --evidence-dir <tmp>/task-crash-graded/evidence`. `cargo test -p maos-bin --test directed_task_22_4`, `task_intake_43_3`, `task_import_43_3`, `task_single_writer_43_3`. `check-env-contract`, `check-failure-modes`, `check-fixture-frozen`, `check-ticket-tree`.
