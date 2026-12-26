---
title: 'pch/43.2 A task and its replay identity commit together in a sealed standalone store'
type: feature
ticket: 2
created: '2026-12-25'
status: in-review
baseline_revision: '9abd128b'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-a-task-and-its-replay-identity-commit-together-in-a-sealed-s.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-task-store/src/lib.rs
  - docs/formal/transition-map.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R3 (epic); INV-5, INV-11; AD-8, AD-9; the frozen cases K01 and K02 at crate level.

**Problem:** A directed task, its replay identity and its text live in memory and in log rows: a crash between the accept row and delivery loses the key, an acknowledged task can vanish, and task text sits in clear in the audit trail. There is no store that can answer "what did the Host accept" independently of what a caller saw.

**Approach:** A new crate `maos-task-store`: one standalone SQLite file (WAL, `synchronous=FULL` verified, mode 0600, one writer, a lifetime flock that is ownership and not a log lock) in which the sealed task, its per-task data key, its scoped key mapping, its request fingerprint, its operation id and its ledger row commit in one transaction, with verified durability, before any acknowledgement. An uncertain commit, fsync or `synchronous` check writes a durable fence file that refuses every later open until an operator clears it. Request text and results are sealed with `seal_at_rest` bound to the task id, kind and schema version, under a key custody (the enterprise KMS when healthy, else a local master key); no key, no accept.

## Boundaries & Constraints

**Always:** Crash points exist only under the cargo feature `crash-points` and in this crate's unit tests, and the feature does not compile in a release profile. The key port is never called while the writer is held. The fence file is a fixed 512 bytes overwritten in place, so raising it allocates nothing. `reason` is a closed set (`FAILURE_REASONS`: 21 codes, the contract's added and kept reasons, `erased`, `peer_origin_unsupported` and the eight typed reasons runners produced before the store). Task text, results and key bytes never reach a `Debug` rendering, a log line or a panic message.

**Never:** Evict a live identity to make room. Call a seal variant that passes plaintext through. Change `maos-kernel-core`, the frozen fixture or the evaluator.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| S1 | Concurrent identical accepts | one scoped key, two callers | one task; the second gets the original | none |
| S2 | Changed request under a key | same key, other text | `key_conflict`, nothing written | typed |
| S3 | Kill before COMMIT / after COMMIT | `crash-points` child, SIGKILL | no task and no mapping / the task with its operation id | retry finds it |
| S4 | Uncertain commit or fsync | injected fault, failed durability check | `task_store_fenced`, fence file written, next open refuses | `clear_fence` then the open reads what committed |
| S5 | Key unavailable | no key port, unhealthy port, unreadable key | `task_seal_unavailable`, nothing written, no store created by a keyless open | typed |
| S6 | Full disk or the page cap | `SQLITE_FULL`, `max_store_bytes` | `task_store_full`, no fence, nothing evicted | typed |
| S7 | A ciphertext moved to another row | copied sealed bytes | fails to open (associated data) | typed |
| S8 | A caller waits for the writer while a fence is raised | two waiters | both see the fence | `Fenced` |
| S9 | Mapping cannot be written | planted trigger on `idem` | no task, no data key, no ledger row | no fence (known state) |
| S10 | Directory chain created | `private_dir` on three new levels | the parent of each level is synced, outermost first | the open fails |

</frozen-after-approval>

## Code Map

New: `crates/maos-task-store/` (`lib.rs`, `store.rs` opener and lifetime lock, `schema.rs`, `accept.rs`, `intake.rs` import and lifecycle writes, `view.rs` readers, `seal.rs`, `keys.rs` scoped digests, `custody.rs`, `fence.rs`, `durability.rs`, `fs.rs`, `crash.rs`, `trace.rs`, `model.rs`, `error.rs`, `clock.rs`, `src/tests/`), `scripts/check-release-no-crash-points.sh`. Edited: `crates/maos-secrets` (associated-data seal variant, zeroized `LocalMasterKeyKms`), `crates/maos-bin/Cargo.toml` and `src/lib.rs` (the `crash-points` feature and its release `compile_error!`), `docs/formal/transition-map.md` (three rows name their emitters), `docs/controls/failure-modes.toml` (`task_store_write`, `task_seal`), `.github/workflows/discipline.yml`, `xtask/gate-registry.toml`, `xtask/release-ready-required.toml` (job `release-no-crash-points`).

## Tasks & Acceptance

- [x] Opener, schema v1, accept transaction, sealing, custody, fence, durability check, crash points (K01 and K02 kinds).
- [x] The independent review of 2026-12-25: findings 1 to 12, one test each in `src/tests/review.rs`.
- [x] Store emits `store_commit` and `fail_unstarted`; a fence emits nothing (the model has no fence event); `check-trace` accepts a real store trace.
- [x] Planted reds, proven this session by editing the source, running the named test and restoring the file: finding 1 on the accept path (both post-lock fence checks removed: red; the second only: green, a redundant defence), finding 6 (the check opens the WAL by path: red), 12a (marker mismatch without the fence file: red), 12c (the request text in `Debug`: red), the key mapping in a second transaction (red, new test `a_key_mapping_that_cannot_be_written_leaves_no_task`), eviction at the cap (red), `private_dir` syncing only the last parent (red, new test).
- [x] `private_dir` syncs the parent of every directory it creates; `private_dir_syncing` is the seam the test uses.
- [ ] A real `ENOSPC` run: finding 5 is proven with a synthetic `SQLITE_FULL` and the page cap only.
- [ ] The `release-no-crash-points` job has not run on a runner.
- [ ] Architect: review the two decisions beyond the rulings (the 512-byte fence file; `peer_origin_unsupported` as the thirteenth reason).

## Implementation Notes

`LocalMasterKeyKms` is now zeroized, has a redacted `Debug` and is not `Clone`; `zeroize` is a required dependency of `maos-secrets`. The Host maps a reason outside the closed set to a known code (`closed_reason`, fallback `reply_unavailable`); legacy imports map an unknown reason to `legacy_interrupted`. As an unprivileged user, finding 6's red is provable by `chmod 000` on the WAL path; as root it would pass either way, and the test says so.

## Plan Change Log

- 2026-12-25: the review's twelve findings were taken before 43.3 built on the crate (Main).
- 2026-12-25: the unproven reds listed in the first hand-off were proven or replaced by a sharper test (this entry).

- 2026-12-26: `deadline_exceeded`, `session_changed`, `no_answer`, `invalid_task`, `inference_refused`, `memory_refused`, `halt_refused` and `extraction_abstained` added to the closed set and the contract's `reasons_kept` (Main): a typed reason an operator or peer sees today must not degrade to `dispatch_refused`. The runner producers are `TurnError::reason` and Mira's `TaskError::code`; the Host's own `dispatch_refused` sites stay.

- 2026-12-25 (43.3 review round): `TaskStore::replay_of` replaces `lookup` (read-only answer of an identical retry, shares `known` with the accept transaction, and emits `replay`); `replay_window_ns()` is deleted (the config field is read directly); the store emits `replay`, and `store_commit` for a task `import_legacy` wrote, so every event that follows a task's commit has one before it; the trace test `a_store_run_writes_the_trace_the_gate_checks` writes the file CI checks (`TASK_STORE_TRACE_OUT`).

## Verification

`cargo test -p maos-task-store` and with `--features crash-points`: 52 passed each. `cargo test -p xtask check_trace`. clippy and fmt of `maos-task-store`, `maos-secrets`. `check-failure-modes`, `check-ship-gate-completeness`, `check-log-openers`.
