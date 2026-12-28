---
id: 2
type: story
title: "A task and its replay identity commit together in a sealed standalone store"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R3]
okrs: [OKR-7]
invariants: [INV-5, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml, crates/maos-secrets/src/lib.rs, crates/maos-persistence/src/lib.rs, docs/controls/failure-modes.toml]
after: [1]
refined: true
hitl: false
risk: high
---

# A task and its replay identity commit together in a sealed standalone store

## Description

Builds `maos-task-store`, a standalone SQLite crate outside the kernel, and proves it by its own tests; nothing in the Host calls it yet (intake is story 43.3). Its opener follows AD-8: WAL, `synchronous=FULL` verified after it is set, mode 0600, one writer, a lifetime `flock` that is ownership and not an audit lock, and a durable fence after a failed commit, fsync, directory sync or `synchronous` check. Request text and results are sealed at rest with `seal_at_rest` through a key port, one data key per task, with the task id, kind and schema version bound as associated data; with no healthy key the store refuses to accept. One `BEGIN IMMEDIATE` transaction commits the task, its key, the scoped key mapping, the request fingerprint, the operation id and the ledger entry together, durable before any acknowledgement. Crash hooks exist only under the cargo feature `crash-points` and a release check fails if any is compiled in.

## Requirements

- **R3 (43.2; AD-8, AD-9):** When a task is accepted, the store shall commit the sealed task, its state, per-task key, scoped key mapping, request fingerprint and operation id in one transaction, with verified durability, before any acknowledgement; it shall fence on an ambiguous commit and refuse when sealing is unavailable.

## Acceptance from the design

- **Crate.** `crates/maos-task-store` is a workspace member outside `maos-kernel-core`; it is added to the workspace, the declared member count that `check-workspace-count` reads, `STABILITY.md` and the dependency-closure checks in the same story.
- **Opener (AD-8).** The file is created mode 0600 in a directory that is not world-accessible; WAL; `PRAGMA synchronous` is read back and must be FULL, else the open refuses; one writer; an exclusive lifetime `flock` on a lock file beside the store (the existing `maos_persistence::advisory_lock::AdvisoryLock` helper) held for the process lifetime, so a second opener is refused with a typed error. The flock is ownership, not a task lock and not part of E36's lock order.
- **Fence.** After a failed commit, fsync, directory sync or `synchronous` check, a fence file is written durably and every later open refuses with `task_store_fenced` until an operator clears it; after the fence is cleared the next open reads what committed. Nothing is accepted while fenced.
- **Tables.** `meta`, `task`, `idem`, `attempt`, `ledger`, `task_key` and `tombstone` with the columns of `contract.yaml` `store.tables`, including `requires_assertion`, `class_id`, `current_attempt`, `erasing`, `acceptance_logged`, `terminal_logged`, `claims_retiring`, `claims_retired`, `replay_until_ns` and `commit_seq`. Stored task states are `accepted`, `running`, `completed`, `failed`, `halted`, `orphaned`; `interrupted` is not a state the schema can hold.
- **Accept transaction.** `BEGIN IMMEDIATE` writes the task row, the wrapped per-task data key, the `idem` mapping, the request fingerprint (keyed HMAC), the operation id and the ledger entry. It first checks the scoped key (the new digest and, for an imported row, the legacy digest), the fingerprint, the per-Spirit, host and A2A quotas counted from non-terminal rows inside the same transaction, and the size cap. Commit and verified durability precede the return.
- **Retry rules.** An identical request under a known scoped key returns the original task, its state, its original operation id and its replay window; a different fingerprint is a typed conflict (`key_conflict`); concurrent identical requests yield one task; no key yields a fresh task; an unreadable store refuses; absence is never inferred.
- **Cap.** At `max_store_bytes` (default 1 GiB) accept refuses and no live identity is evicted.
- **Sealing.** `seal_at_rest` through a `KeyManagementPort`: the enterprise KMS when configured and healthy, else `LocalMasterKeyKms` over a 32-byte master key created at first open and held in the Host secret store. A new variant binds `(task_id, kind, schema_version)` as associated data, so a ciphertext copied to another task or kind fails to open. The optional variants that return plaintext (`seal_at_rest_opt` with `None`, `seal_row_at_rest` with the KMS off) are never called, and a `kms-fault-inject` build cannot ship. No key port, an unhealthy port or an unreadable key refuses accept (`task_seal_unavailable`). Assertions and bearer credentials are never stored.
- **Where the master key lives** on each supported install is chosen here from the Host's secret stores and written in the plan; until then it is unverified.
- **Crash hooks.** Under the cargo feature `crash-points` the crate declares the points `task_store.accept.before_commit` (kill, inside the accept transaction before COMMIT) and `task_store.commit.sync_fault` (fault, an injected error from the `synchronous` check after the transaction); each prints `crash-point <name>` as its announce line. Without the feature no crash-point symbol exists in the crate or in a release build, and a release check fails if one does.
- **Controls.** `docs/controls/failure-modes.toml` gets `task_store_write` and `task_seal`, both `closed`, with the fault tests `task_store::fsync_error_fences_and_refuses_accept` and `task_store::missing_or_unhealthy_key_refuses_accept`, and their codes' prefixes registered as families for `check-failure-modes`.
- **Trace emitters.** The store emits the `maos.task-trace.v1` events for accept, commit and fence, and the transition-to-code map gains the rows (story 43.1).

## Crash hooks and frozen cases

Hooks this story must declare, exactly as named in `crash-boundary-manifest.json` (`hook_story` 43.2): `task_store.accept.before_commit` (kind `kill`) and `task_store.commit.sync_fault` (kind `fault`). Each is a quoted string on a non-comment line in a `src` file of `crates/maos-task-store` that also names the `crash-points` feature, which is what `hooks_declared_in` of the evaluator searches for.

Frozen cases: none is graded in this story. K01 (`task_store.accept.before_commit`) and K02 (`task_store.commit.sync_fault`) need a Host with intake, so they turn green in story 43.3; this story proves the same behaviour at crate level with tests named `task_crash::k01_*` and `k02_*` inside the crate's own tests only as library checks. Ruling (Main, 2026-12-25): hooks and crate proof in 43.2, graded run in 43.3; the frozen fixture labels K02 `story: 43.2` and wins, and `contract.yaml` `case_owner` keeps K02 under 43.2 with that note.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-11` (payloads out of the signed log)
- Must not change: The Host: no production code calls the store; the in-memory key map, the audit-row paths and every existing test behave as before.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).
- Must not change: `seal_at_rest` and `open_at_rest` for their existing callers: the associated-data variant is additive; rows sealed by the old function still open.
- Must not change: The frozen fixture and the evaluator.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R3 (one task) | Two threads accept the same scoped key with identical requests | One task, one operation id; both callers hold the same id | Crate test. Planted red: drop the `BEGIN IMMEDIATE` (use deferred): two rows appear and the test fails |
| Req R3 (conflict) | Accept, then the same scoped key with changed text | Typed `key_conflict`; the original row unchanged | Crate test. Planted red: compare the fingerprint before the transaction: a concurrent change slips through and the race test fails |
| Req R3 (kill around commit) | Kill (child process) at `task_store.accept.before_commit`, and after commit | Respectively no task, and the original task with its operation id | Child-process test with the crash hook (feature on). Planted red: write the key mapping in a second transaction: a kill between them leaves a mapping with no task and the test fails |
| Req R3 (file properties) | Open a store; stat the file; read `PRAGMA journal_mode` and `synchronous`; open a second opener | Mode 0600, WAL, FULL; the second opener is refused by the lifetime flock | Assertions on the file. Planted red: skip the read-back of `synchronous`: a store opened with NORMAL accepts and the test fails |
| Req R3 (fence, K02 at crate level) | Inject an fsync error (`task_store.commit.sync_fault`); reopen; clear the fence; reopen | The accept returns `task_store_fenced`; the next open refuses; after clearing, the open reads what committed (the task or no task); nothing is accepted while fenced | Crate test. Planted red: ignore the injected error: the accept reports success and the test fails |
| Req R3 (key) | No key port; an unhealthy port; an unreadable master key | Accept refuses with `task_seal_unavailable`; no row is written | Crate test. Planted red: fall back to `seal_at_rest_opt(None, ..)`: plaintext is stored and the byte scan below fails |
| Req R3 (associated data) | Copy one task's `sealed_request` into another task's row, and into another kind; open | Both fail to open | Crate test. Planted red: use the constant `b"maos.at-rest.v1"`: the copy opens and the test fails |
| Req R3 (cap) | Fill to `max_store_bytes`; accept once more | Refused; every earlier task still readable; nothing evicted | Crate test. Planted red: evict the oldest terminal row to make room: the first task disappears and the test fails |
| Req R3 (sentinel) | Accept a request carrying a unique sentinel; scan the database and WAL bytes; then decrypt | Absent from database and WAL bytes; present after decrypt | Byte-scan test. Planted red: store `sealed_request` unsealed: the scan finds the sentinel |
| Req R3 (release build) | Build the crate and the Host binary without `crash-points`; scan for any `crash-point` symbol or announce string | None present; the check fails if one is | Release check (an xtask gate or a script step, builder's choice) with a planted `#[cfg]`-less hook as its red |
| Req R3 (hook names) | Run the evaluator's `hooks_declared_in` over the tree | It finds exactly `task_store.accept.before_commit` and `task_store.commit.sync_fault` as declared | Evaluator unit run. Planted red: put the name in a comment only: not found and the check fails |
| Controls | `cargo xtask check-failure-modes` | `task_store_write` and `task_seal` rows are `closed` and name tests that exist | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run `cargo test -p maos-task-store` and see one task from concurrent identical accepts, a typed conflict for changed text, a fence after an injected sync fault that blocks the next open until cleared, a refusal with no healthy key, a copied ciphertext failing to open and the sentinel absent from the database and WAL; run the evaluator's hook scan and see the two hooks declared; build without `crash-points` and see no crash-point symbol.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, HEAD `9abd128b`, story 43.0 built) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-secrets/src/lib.rs:485-523` `seal_at_rest` (fixed associated data `b"maos.at-rest.v1"` at `:505`; a `kms-fault-inject` build returns plaintext), `:526-535` `seal_at_rest_opt` (`None` returns plaintext), `:551-563` `open_at_rest` (same constant at `:560`), `:445-480` `LocalMasterKeyKms` (`from_master_key`, wrap with `maos.kms.wrap.v1`), `:308-330` `EncryptedFileSecretStore`; `crates/maos-domain/src/ports/key_management.rs:21` `KeyManagementPort`: the primitive and the key port; the associated-data variant is added next to `seal_at_rest`.
- `crates/maos-bin/src/main.rs:4395-4410` (an encrypted-file secret store needs a configured KMS and exits 78 without one) and `:4456` `FallbackSecretStore`: today a default Host has no KMS, which is why a local master key is needed; where it is held is chosen here and the secret-store API may need a new key name.
- `crates/maos-persistence/src/advisory_lock.rs:32` `AdvisoryLock`, `:39` `try_acquire`, `:53` `acquire` (written in 36.2-A, `0600`, symlink refused): the lifetime flock.
- `Cargo.toml:3-67` workspace members (`crates/maos-tlog` at `:64`), `xtask/src/main.rs:449` the kernel-design sentinel that `check-workspace-count` reads, `STABILITY.md`: the registration of a new crate.
- `crates/maos-tlog/src/schema.rs`, `state.rs`, `crates/maos-iac/src/adapter/transparency_log/log_connection.rs`: the model for an AD-8 opener and a table module in this workspace (the store's own opener is separate and not part of the log opener gate, `xtask/log-openers.toml`: the new `Connection::open` site needs an entry with status `not_log`).
- `crates/maos-eval/src/task_crash/evaluate.rs:174-222` `hooks_declared_in`: a hook is a quoted point name on a non-comment line of a `crates/*/src` file that also contains the text `crash-points`; `crates/maos-eval/src/task_crash/kill.rs` `announce`: the announce line format `crash-point <name>`.
- `docs/controls/failure-modes.toml` (`[[control]]` rows and `[[family]]` prefixes, last family at `:347`), `xtask/src/check_failure_modes.rs`, `xtask/error-catalog.toml`: the two rows, their families (`task_store_`, `task_seal_`) and catalog entries.
- New: `crates/maos-task-store/` (`Cargo.toml` with features `crash-points` and default `kms-fault-inject` off, `src/lib.rs`, opener, schema, accept, seal, view), `crates/maos-secrets/src/lib.rs` (the associated-data variant), and one release-build check.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#4-seam-c1-the-store-sealing-and-acceptance
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (store, sealing, identities)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-8, AD-9)

## Notes

- Where the master key lives on each supported install is chosen here from the secret stores and is unverified until then.
- Ruling (Main, 2026-12-25): K02 stays labelled 43.2 in the frozen fixture and in `contract.yaml` `case_owner` (one line, annotated: hooks and crate proof in 43.2, graded run in 43.3). The architect had proposed moving it to 43.3; the frozen fixture wins and `generate.py --against-contract` keeps passing.
- Decision (architect, 2026-12-25): graded crash tests live in `crates/maos-bin/tests/task_crash/` as module `task_crash`, because `maos-bin` dev-depends on `maos-eval` and the reverse edge would be a cycle; the contract's names `task_crash::kNN_*` stay. The design's text names `crates/maos-eval/tests/task_crash.rs`.
- Open assumption: which Host secret store holds the master key on every install, and whether a default Host without a KMS can create one at first open, is unverified (design section 4); the plan records the choice and the install paths tested.
- Open assumption: the store's rows use SQLite storage classes consistently so that the byte scan finds no plaintext; sealed columns are BLOBs. `[INFERENCE]`.
- The store is a new durability domain separate from the log and is never one transaction with it; this story holds no log lock and takes none (lock rule, design section 4).
- Decision (Amelia, 2026-12-25): key custody is chosen and written in `contract.yaml` `sealing.key_custody`: with no KMS the master key is a 0600 file `<MAOS home>/secrets/task-store-master.key` (directory 0700, never regenerated beside an existing store), not the Host secret store, because the default store is the OS keyring with the process environment as fallback and a headless Host loses an environment-held key at restart. The limit is stated there: it protects a copied store, WAL or log backup and other local users, not a reader of the Host user's files, a whole-home backup or the running Host's memory.
- Decision (Amelia, 2026-12-25): the keyed-digest secret (`idem_key`) is a random 32-byte secret wrapped by the key port and kept in `meta.wrapped_idem_key`, not an HKDF of the master key (a KMS never exposes its master key); the contract's `identities.scoped_key_digest` says so. Fields are length-prefixed.
- Decision (Amelia, 2026-12-25): one data key per task is wrapped by the key port (`task_key`); each sealed column is `seal_at_rest_bound` under that data key as a local key port, so deleting the `task_key` row destroys the only copy (erasure, 43.10). The associated-data variant lives in `maos-secrets` (`seal_at_rest_bound`, `open_at_rest_bound`) and never returns plaintext.
- Contradiction, proposed ruling: the verification table's planted red for the race ("drop the `BEGIN IMMEDIATE`: two rows appear") cannot produce two rows, because the unique `(scope, key_digest)` index refuses the second insert; with a deferred transaction the loser gets `SQLITE_BUSY` instead. The race test drives six raw connections against the same file and requires every caller to succeed with one id, which the deferred variant fails.
