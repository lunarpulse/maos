---
title: 'pch/36.2-B A scrub leaves a signed receipt and never changes the tree'
type: feature
ticket: '2B'
created: '2026-12-25'
status: built
baseline_revision: '26ba3e44'
route: full
route_source: auto
risk: high
review: independent
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/tickets/story-a-scrub-leaves-a-signed-receipt-and-never-changes-the-tree.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E36-REQ-34, -92 to -94, -126, -127, -139, -140, -150 to -157, -186, -192, -193, -195, -198, -199; INV-1, INV-4, INV-5, INV-6, INV-11; AD-34, AD-35; C-4, C-10; contract v1.6.0 rulings r1 to r4 and v1.6.1 (a kind 7 `lifecycle.load` row keeps its intent).

**Problem:** A scrub rewrites a row the evidence tree already commits to, and nothing records that it happened, in what order it takes its locks, or what a kill in the middle of a sealed scrub leaves behind. Every log and segment connection is opened its own way, so `secure_delete` is not guaranteed.

**Approach:** Part 1 (builder `AmeliaOpenerMove`): one opener, `maos_tlog::open_log_connection`, every site migrated, `cargo xtask check-log-openers` with no exemption. Part 2 (this plan, builder `AmeliaScrub`): receipts and the mutation protocol. A live scrub is one transaction that reads the salt, computes the commitment from the values as stored, records the shred row once, deletes the salt, bumps `mutation_epoch`, signs the receipt, rewrites the row in one `UPDATE` and appends the marker. A sealed scrub is refused without keys, then runs as a phased protocol with a durable `tlog_op` row and recovery by phase at boot. Both take the erasure flock first.

## Boundaries & Constraints

**Always:** the tree never changes (no leaf, no signed head); a Host with no `tlog_state` keeps no evidence (only `tlog_op` may exist) but still rewrites the columns, takes the flock and refuses a keyless sealed scrub; comments state constraints; no `unwrap` in production; `maos-kernel-core` gains no line.

**Never:** change the forget sweep's matching, the fixture, or 36.2-A and 36.2-C data; rewrite a row whose intent is `principal.forget`, `.held`, `.intent`, `distillate.redacted` or `principal.uninstall.*`.

## I/O & Edge-Case Matrix

The story's Verification table is the matrix; each row has a test named in Tasks.

</frozen-after-approval>

## Code Map

- `crates/maos-tlog/src/receipt.rs`: receipt body, key id, stored line (contract check vector, 331 bytes).
- `crates/maos-tlog/src/scrub.rs`: `record_scrub`, steps 1 to 6 in the caller's transaction; `Signing::{Absent, Preferred, Required}`.
- `crates/maos-tlog/src/op.rs`: `tlog_op` rows, phases, byte counter; `schema.rs` exports `OP_TABLE_SQL`.
- `crates/maos-tlog/src/erasure_lock.rs`: the flock and a thread-local rank check that panics in a debug build when the flock is taken while the gate, `erasure_holds` or the adapter mutex is held. New dependency `rustix` 1.1 (`fs`), already in the lockfile.
- `crates/maos-iac/src/adapter/transparency_log/scrub_protocol.rs`: the phased protocol, recovery, `ErasureState`, bounded truncate, marker shapes, the update statements.
- `transparency_log.rs` (`write_erasure_body`, `scrub_forget_frames`), `erasure_sweep.rs`, `rotation.rs` (`scrub_segment`, `sweep_sealed_segments`, `gate()`).
- `crates/maos-bin`: `host_config.rs`, `env_contract.rs`, `audit_rotation.rs` (key `audit_scrub_truncate_wait_secs`, boot recovery per tick).
- `crates/maos-audit/src/fr4_classifier.rs`: writer shapes move to `scrub_protocol.rs` and gain `forget_intent_id`.

## Tasks & Acceptance

**Part 1: the opener (E36-REQ-155, -156)**
- [x] Move the opener to `maos-tlog` (ruling r1) and migrate the 34 log sites; 7 sites are `not_log`; the gate has no `legacy` status; the ATTACH in `delete_sealed_prefix` is a `not_log` entry. Gate tests: 23 in `check_log_openers`.

**Part 2: receipts and the protocol**
- [x] Live scrub, active store: `scrub_tests::live` (one transaction seen from a second connection at signing time, root recomputed equals the signed root, chain, none-then-pc, race with a window, keyless, dormant, one statement by trigger, protected intents).
- [x] Sealed refusal without sealer or key leaves segment bytes, log rows and counters identical: `sealed::a_sealed_scrub_without_its_keys_is_refused_before_any_change`.
- [x] Sealed protocol and final state: `sealed::*`; markers carry `forget_intent_id` (OD-14 A: no production reader of `principal_id` in a kind 11 marker; two maos-audit tests counted by it and now count by intent).
- [x] Kill after every durable step, table of ten cases (step, phase, what recovery does): `crash::recovery_completes_or_undoes_a_sealed_scrub_killed_at_every_step`; stalls (key gone, damaged old segment, altered replacement with its digest repaired): `crash::recovery_*`; windows before the range continue: `crash::only_the_windows_that_overlap_a_pending_operation_wait`.
- [x] Raw bytes (database, WAL, segments), pre-upgrade negative case, `scrub_wal_pending` with a pinned reader and an injected clock: `bytes::*`.
- [x] Lock order: killed holders, two processes, gate-before-flock panics: `locks::*`.
- [x] Readers: `readers::*` (one test per reader; reader 1 per v1.6.1, retract refuses with `retract_authority_violation`); documented negatives.
- [x] Receipts checked by `tools/verify-evidence/verify.py`: `verifier::*`.

## Implementation Notes

**Part 1.** The opener lives in `maos-tlog` so `maos-audit` reaches it without the adapter crate; `maos_iac::adapter::transparency_log` re-exports it. Roles: `Live`, `Segment` (existing read-write file), `Staged` (created), `ReadOnly`, `ReadOnlyImmutable`.

**Part 2.**
- *Order of a live scrub* follows the contract; `record_scrub` runs before the `UPDATE`, so a commitment computed after the rewrite would change every leaf (planted red).
- *Receipt storage:* `tlog_receipt.body` keeps the whole `receipts.jsonl` line so an exporter copies it.
- *Sealed protocol:* phases `shredded`, `staged`, `manifest_staged`, `renamed`; the `tlog_op` blob holds replacement bodies, their digests and the marker payloads; recovery decodes it, checks each body against its receipt, and redoes the renames by digest. A damaged staged artifact is rebuilt from the old file; recovery stalls only when the key is gone, the old file fails the digest its manifest signs, or a replacement was altered.
- *Locks:* flock, gate, `erasure_holds`, adapter mutex; boot recovery and every policy tick call `recover_interrupted_scrubs`.
- *Truncate:* `complete_scrub_truncate` retries without holding the adapter mutex; on timeout `scrub_wal_pending`, retried by `rotation_due`.
- *v1.6.1:* `FULL_BODY_UPDATE_SQL` keeps `intent` on a kind 7 `lifecycle.load` row so the admission owner map still meets it.
- *Dormancy:* `tlog.erasure.lock` may exist on a dormant Host; `tlog.cycle.lock` and the signer file may not.

## Review pass (independent review of 9b888f5c)

Fixed, each with a regression test in `scrub_tests/review.rs` unless noted:
1. Every tombstoned row (`intent = 'frame.scrubbed'`, kind 11 kernel tombstones) seeds the sealed scan and `state.sources`, so a forget run again after recovery still scrubs the distillates that cite them.
2. `wal_truncate_owed` starts `true` for a file-backed adapter (`bytes::a_pending_wal_truncate_is_retried_after_a_restart`).
3. `expire_segments` takes the erasure flock before the gate and skips a segment with a pending `tlog_op`.
4. `maos_tlog::op::check_activation_allowed(conn)` errors while any `tlog_op` exists (unit test in `op.rs`, adapter test in `review.rs`).
5. Recovered rows are credited only to the forget whose intent id the operation carries.
6. `scrub_forget_frames` leaves a thread-local `ScrubReport` (`take_scrub_report`); the operator door reads it right after `forget_with_reason` and the forget outcome carries `scrub_unreceipted`, `scrub_wal_pending` and `erasure_claim` (`operator_door::scrub_report_tests`). The late sweep of `hook_pump` adds the same two keys.
7. The staged-file check streams two cursors (no vector of the segment); on the straight path the staged file and manifest this run wrote are not read back to be hashed (`the_straight_path_hashes_each_file_once`: two passes).
8. User-supplied paths go through `maos_tlog::canonical_log_path` (backup, loom-lite canonical read, escape detector, SIEM connection); test `log_connection::a_path_through_a_symlinked_directory_opens_once_it_is_canonical`.
9. `identity.asserted` opens with a zero busy timeout (`identity_asserted_does_not_wait_for_a_busy_log`).
10. The staged-file check compares every column of every untouched row and the four side tables.
11. `audit.segment.resealed` is journaled before the final transaction (at least once); the stalled line prints once per distinct reason (`stall_message_tests`); `HELD` counts per rank (`a_nested_guard_of_the_same_rank_leaves_the_outer_one_marked`); the lock file is created `0644` and opened read-only when it exists.
- Boot recovery (`recover_scrubs`, WAL retry included) runs at the head of every loop turn BEFORE the policy is read: `tests/boot_scrub_recovery_36_2b.rs`.
- Real kills: `locks::a_process_killed_with_the_work_copy_made_...` and `...between_the_renames_...` SIGKILL a child paused by a test hook and finish the scrub in a second process.

### Call sites 36.2-D must add (nothing calls them yet)
- `TransparencyLogAdapter::install_evidence_signer(signer)` at Host start once the store is active (before the first forget; without it a sealed scrub of an active store is refused and a live one is unreceipted).
- `maos_tlog::op::check_activation_allowed(&conn)` as the first step of activation, before `create_tables`/`insert_state`.
- Boot order: `recover_scrubs` (maos-bin `audit_rotation`) runs inside `spawn_rotation_task`; activation must wait for it.
### For 36.2-B2 / 36.5
- `erasure_state()` is the typed status for `maosctl audit status`; the forget outcome already shows it per forget.
- Export must refuse while `degraded_erasure_recovery` is `Some`.

## Plan Change Log

- 2026-12-26: review pass above; contract unchanged.
- 2026-12-25: reader 1 divergence (a scrubbed kind 7 load row was lost to the owner map) reported; ruled in v1.6.1 and built.

## Design Notes

OD-14 result: A. The shape table of `fr4_classifier.rs` names the field and reads no value; no other reader found. Old `principal_id` shapes stay in the table for markers already in logs.

## Risk Register

- A sealed scrub with receipts needs the evidence signer installed; 36.2-D installs it at activation, so until then an active store cannot be sealed-scrubbed (refused, nothing changed).
- The sealer's manifest digest is taken as SHA-256 of the manifest bytes (the contract's definition); the registry value therefore follows the bytes, not the sealer's own string.

## Verification

`cargo test -p maos-iac --lib` (171), `-p maos-iac` (309), `-p maos-tlog`, `-p maos-cli` (290), maos-audit classifier and gdpr suites, maos-bin audit and forget suites, the six xtask gates, `cargo fmt --check`. Planted reds: epoch bump, unconditional shred insert, refusing a keyless live scrub, sealer check after the first transaction, recovery without the receipt check, dimensional scrub rewriting columns, unprotected `distillate.redacted`, flock after the gate, commitment after the rewrite, signing after the commit, marker field renamed, unbounded truncate wait.
