---
id: 10
type: story
title: "Forgetting and purge remove sealed task content and keep no resurrectable retry"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R11]
okrs: [OKR-7]
invariants: [INV-5, INV-11]
context: [crates/maos-bin/src/purge.rs, crates/maos-bin/src/purge_runtime.rs, crates/maos-task-store/src, docs/controls/failure-modes.toml]
after: [8]
refined: true
hitl: false
risk: high
---

# Forgetting and purge remove sealed task content and keep no resurrectable retry

## Description

Joins the task store and its key material to the forget flow and to `maos purge`, with a durable erase intent. The first transaction sets `erasing` and, for a live task, ends it `failed` `erased` with its replay deadline, so a late runner result is refused and stored nowhere. Sealed content and the wrapped key are then deleted with secure delete; one transaction deletes the idempotency rows and inserts their tombstones (digest read from the idem row, expiry the task's deadline); the WAL is truncated and verified; completion is reported only after the verification. Recovery finishes an intent before intake opens. The replay-window, result-retention and ledger-pruning sweeps are implemented here, and what is not erased is disclosed.

## Requirements

- **R11 (43.10; INV-5, INV-11):** When task data is forgotten or purged, the Host shall erase sealed content, keys and indexes through a crash-recoverable protocol, fence and terminalize a live task before its mapping is replaced by a tombstone carrying its deadline, in one transaction, and refuse to report an unverifiable erasure complete.

## Acceptance from the design

- **Intent (transaction 1).** Sets `erasing = 1`; if the task is not terminal it ends any active attempt and moves the task to `failed` reason `erased` with `replay_until_ns = now + replay window`. From then `terminalize` is refused for it (it is terminal and `erasing`), so a late runner's result is never stored; no delivery or admission happens for the identity.
- **Content.** Sealed request and result and the wrapped data key (`task_key`) are deleted with secure delete.
- **Mapping and tombstone (transaction 2).** The `idem` rows are deleted and their tombstones inserted in one transaction; the digest is read from the `idem` row inside it, never from the task row (which holds a fingerprint). The tombstone expires at the task's `replay_until_ns`, so no running task is ever left with a mapping and no deadline.
- **WAL and completion.** The WAL is truncated and verified; erasure is reported complete only after the verification (sealed content, wrapped key and index rows gone; the sentinel absent from database, WAL and a byte scan). An erasure whose verification fails is not reported complete.
- **Recovery.** An intent found at boot is finished before intake opens, from whichever step it stopped at; each step is idempotent.
- **Retry under a tombstone.** A retry of the erased key creates no task before the window ends and creates a new task after it, as published, on both sides of the window.
- **Sweeps.** Terminal tasks are removed at result retention (30 days by default) after folding into the ledger summary; idem rows and tombstones expire at the window; a ledger row is pruned only when `claims_retired` is set and retention has passed; a replay window longer than retention is refused at boot (43.3).
- **Flows.** The forget flow and `maos purge` include the task store and its key material (`maos purge` lists the store root and the master-key entry in its roots and its receipt).
- **Disclosure.** Not erased: filesystem snapshots, backups, exported bundles, SSD wear levelling, external systems, raw media, effects already in flight (E42 owns stopping a turn); the log's actor field is E36's forget flow.
- **Row.** `task_erasure` (`closed`; fault test `task_erasure::unverifiable_completion_is_refused`).

- **Annotations (E39 ask).** The erase intent deletes the task's `task_halt_resolution` and `task_outside_word` rows in the same transaction as the sealed content; the `halt_resolved` claim holds no content and leaves with the other claims at retirement. Planted red: a sentinel word and resolution that survive erasure.

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.10): `erase.after_intent` (kill, after the erase intent transaction committed), `erase.after_content_delete` (kill, after the sealed content and wrapped key are deleted), `erase.after_mapping_delete_and_tombstone` (kill, after the transaction that deletes the mappings and inserts their tombstones committed), `erase.before_wal_truncate` (kill, after both erase transactions, before the WAL truncate) and `erase.after_complete` (kill, after erasure was reported complete). The point `erase.live_task` is an input point and needs no hook.

Frozen cases this story turns green: **K24**, **K25**, **K26**, **K27** and **K28** (each `completed`, 1 delivery, the erasure resumed or finished; K27 additionally: a retry does not create a task) and **K38** in its variants `late_runner_result` and `retry_during_window` (`failed:erased`, 1 delivery: a late result is refused, a retry during the window returns no new task until the deadline).

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-11` (payloads out of the signed log)
- Must not change: Live tasks of other identities: erasing one identity touches only its rows and keys.
- Must not change: The log: erasure here removes no log row; audit rows hold no text (43.7) and the actor field is E36's forget flow.
- Must not change: A completed erasure is final: it is never reported again as incomplete by a later boot.
- Must not change: The frozen fixture, the evaluator and the kernel.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R11 (before and after) | Accept a task with a text sentinel and a result sentinel; decrypt both with the key present; erase; scan the database, the WAL and the file bytes | Both decrypt before erasure; afterwards the ciphertext, wrapped key, index row and sentinels are absent | Hermetic test with a byte scan. Planted red: skip secure delete: the scan finds the sentinel |
| Req R11 (K24 to K28) | Kill after the intent, the content delete, the mapping and tombstone commit, before the WAL truncate, after completion; restart | Each restarts to a completed erasure before intake opens; K26's two deletes were one commit (no state with the mapping gone and no tombstone) | Graded `k24_*` to `k28_*`. Planted red: delete mappings and insert tombstones in two transactions: a kill between leaves neither and the test fails |
| Req R11 (K38 live task) | Erase a running task; deliver a late runner result; retry the key during the window | Late result refused and stored nowhere; the task is `failed:erased` with its deadline; the retry creates no task until the deadline | Graded `k38_*` (two variants). Planted red: erase without ending the task: the late result is stored and the test fails |
| Req R11 (tombstone input) | Erase a task whose idem row holds the key digest | The tombstone digest equals the idem row's digest | Test. Planted red: derive the digest from the fingerprint: the retry after erasure creates a task and the test fails |
| Req R11 (both sides of the window) | Retry under the tombstone before and after the deadline | No task before; a new task after | Simulated clock. Planted red: expire the tombstone early: a task appears early and the test fails |
| Req R11 (verification) | Make the WAL truncate fail to verify | Erasure not reported complete; the intent stays | Fault `task_erasure::unverifiable_completion_is_refused`. Planted red: report complete on a failed verification: the test fails |
| Req R11 (sweeps) | Advance the clock past the window and past result retention | Idem and tombstones expire; task rows fold into the summary; a ledger row is pruned only after `claims_retired` | Test. Planted red: prune before `claims_retired`: the restore check of 43.11 would false-fence and this test fails |
| Req R11 (purge) | `maos purge` with a task store present | The store and master-key entry are listed, removed and in the receipt | Purge test. Planted red: omit the store root: the store survives and the test fails |
| Control | `cargo xtask check-failure-modes` | `task_erasure` `closed` with an existing test | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the graded `task_crash` tests K24 to K28 and K38 and see each erasure complete after a kill, a late runner result refused, no task created under the tombstone before its deadline and a new one after it; scan the database, WAL and file for the sentinels and find none after erasure while both decrypt before it; run `maos purge` and see the store in its receipt.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/operator_door.rs:3173` `forget_command` (the forget flow) and `crates/maos-iac/src/adapter/transparency_log/erasure_sweep.rs` (the log-side sweep): where the store's erase call joins.
- `crates/maos-bin/src/purge.rs:76` `maos_roots` (audit, journal, memory, proofs, archives, key roots), `:303` `push`, `:507` `delete_known_secrets`, `:468` `known_secret_keys`, `:495` `secret_receipt_roots`, `:607` `parse`, `:661` `capture`, `crates/maos-bin/src/purge_runtime.rs:118` `collect`, `:289` `remove`: the purge roots and receipt; the master key entry comes from the secret store chosen in 43.2.
- `crates/maos-task-store` (`erasing`, `tombstone`, `task_key`, `idem`, `ledger`) and `crates/maos-secrets/src/lib.rs:308-330` (secure file store for the master key).
- `crates/maos-eval/fixtures/task-crash-v1/observations.json` (the erasure limits and the named observations K24 to K28 and K38 require) and `cases.json` entries K24 to K28, K38.
- `docs/controls/failure-modes.toml`: `task_erasure`.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#10-seam-c6-erasure-and-purge
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (erasure, engineer_decisions)

## Notes

- Limit stated: the in-flight turn of an erased live task cannot be recalled by E43 and its effects are not undone (E42 owns stop); the claim rows say so.
- Open assumption: `PRAGMA secure_delete` and a verified `wal_checkpoint(TRUNCATE)` suffice for the byte scan on the CI filesystem; filesystem snapshots are outside, as listed.
- Contradiction, proposed ruling (Sofia, 2026-12-25): the manifest gives K38's point `erase.live_task` kind `input` with no source hook, but the late runner result and the retry must hit a Host that is mid-erasure; the harness drives them through the Host's own interfaces once the erase intent has committed (a harness wait on the store, not a hook).
