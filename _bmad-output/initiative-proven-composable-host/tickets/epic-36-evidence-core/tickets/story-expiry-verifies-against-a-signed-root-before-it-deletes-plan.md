---
title: 'pch/36.2-B2 Expiry verifies against a signed root before it deletes'
type: feature
ticket: '2B2'
created: '2026-12-26'
status: built
baseline_revision: 'b87cc8ed'
route: full
route_source: auto
risk: high
review: independent
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/tickets/story-expiry-verifies-against-a-signed-root-before-it-deletes.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** E36-REQ-38, -39, -97, -98, -122, -146 to -149, -166, -167, -189 to -191; INV-4, INV-5, INV-10; contract `retention.expiry_state_machine`, `story_rulings_v1_6_0` r5.

**Problem:** Expiry unlinks first, so a segment can be gone before anything proves the tree still verifies the rows that remain.

**Approach:** One durable state machine in `tlog_expired` (`prepared`, `receipted`, `unlinking`, `done`): archive and check the manifest, recompute every leaf of the range against a covering signed root, store nodes and tiles, and sign the expiry receipt in one authorising transaction that re-reads holds and open erasures; then unlink, then release the registry row and sealed ids in one transaction. A Host with no active store expires as before and adds only the `synchronous` check.

## Boundaries & Constraints

**Always:** nothing is unlinked before the receipt is on disk and the archive equals it; a destructive step needs `PRAGMA synchronous` FULL; comments state constraints; no `unwrap` in production; `maos-kernel-core` gains no line.

**Never:** build tree tables on a dormant Host; expire a segment before backfill completes or without a covering head; accept a range that does not rebuild the signed root.

## I/O & Edge-Case Matrix

The story's Verification table is the matrix; each row has a test named in Tasks.

</frozen-after-approval>

## Code Map

- `crates/maos-tlog/src/expiry.rs`: receipt text, node and tile blobs, exact tiles, `verify_range`, `ExpiredNodes`, `tlog_expired` rows.
- `crates/maos-iac/src/adapter/transparency_log/expiry.rs`: the state machine, eligibility, authorising transaction, unlinks, done transaction, leaf walker; `rotation.rs` (`verify_manifest`, registry generation).
- `crates/maos-cli/src/audit_rotation.rs`: `DaemonSealer::verify_manifest`.
- `docs/controls/failure-modes.toml`: `audit_retention` and the `retention_` family.

## Tasks & Acceptance

- [x] Kill at every step and two real killed children: `expiry_tests::machine::a_kill_at_every_step_…`, `expiry_tests::child::*`.
- [x] Archive, receipt and file agreement; holds before and inside the authorising transaction; `synchronous` below FULL; backfill, covering head, key, continuity: `expiry_tests::machine::*`.
- [x] Whole-range recomputation, damaged salt, node or ragged edge, scrubbed rows, exact tiles, two generations: `expiry_tests::proof::*`; unit tests `tests::expiry`.
- [x] A bundle built from a real store verifies: `expiry_evidence_36_2b2`.

## Implementation Notes

- A stored node that differs between a range's nodes and a tile makes the range a mismatch; it is never resolved by choosing one copy.
- Rotation never seals the newest row; test fixtures leave one live row after each segment.
- A segment kept by a mismatch appears in `expire_segments_report`; `expire_segments` ends with `retention_nodes_mismatch` after the whole pass.

## Review pass (agent://FableExpiry, FableHead 5 and 6)

Each finding has a regression test in `expiry_tests::review` (or the file named) and a planted red.

- [x] 1 A sealed scrub and an authorised expiry exclude each other: a pending op names the seq in any state -> `ScrubPending`; `sweep_sealed_segments` first runs `finish_authorised_expiries_locked`. Tests `a_segment_a_sealed_scrub_names_is_never_unlinked_even_with_its_receipt_committed`, `a_sealed_erasure_finishes_an_authorised_expiry_before_it_scrubs`. Reds: drop the pending check for `receipted`; drop the call in the sweep.
- [x] 2 `resume_pending_expiries` (boot and every tick, no policy needed); `check_segment_files` skips `receipted` and `unlinking`. Tests `an_authorised_expiry_is_finished_by_the_resume_and_is_no_segment_file_fault`, `the_resume_leaves_a_prepared_expiry_to_the_policy`. Red: call it only when `keep_days` is set.
- [x] 3 One segment per flock and gate; unfinished first, then at most `NEW_SEGMENTS_PER_PASS` (4) new ones; salts and shred rows read per 512-row window. Test `a_pass_starts_at_most_four_new_segments`. Red: no limit.
- [x] 4 `DueGate` (maos-cli): due on two checks an hour apart by an injected monotonic clock; `ExpiryOptions::admit`. Tests `crates/maos-cli/tests/due_gate_36_2b2.rs`, `a_segment_the_gate_does_not_admit_is_not_started`. Red: admit on first sight.
- [x] 5 An unusable manifest is `ExpirySkip::ArchiveUnusable`; the pass goes on and `expire_segments` fails after it. Test `an_unusable_manifest_is_reported_and_the_other_segments_still_expire`. Red: return at the first.
- [x] 6 The archived manifest must name `after_rowid`, `first_rowid`, `last_rowid` and `row_count` of the registry; the receipt signature is verified before it is stored. Tests `a_manifest_that_names_other_ids_is_refused_before_a_receipt_is_signed`, `a_receipt_signature_that_does_not_verify_is_never_stored`. Reds: skip either check.
- [x] 7 New expiries wait on `degraded_continuity`, `degraded_segment_files` and `degraded_erasure_recovery` (typed skips); `force_checkpoint` runs before any lock. Test `a_pending_sealed_scrub_of_another_segment_holds_new_expiries`. Red: ignore the blocker. Not tested: the runtime continuity and file-fault states need a started evidence store.
- [x] 8 The WAL checkpoint runs on every path to the unlink (also a resume), three tries with the mutex released. Test `a_resumed_expiry_forces_the_wal_out_again_before_it_unlinks`. Red: checkpoint only after the authorising transaction.
- [x] 9 The archive and `expired/` are fsynced at the top of `unlink`; `undo_prepared` removes the copy before the row. Not testable by a hook; read in review.
- [x] 10 The adapter's writer sets `PRAGMA synchronous = FULL` ( `the_live_writer_is_full`; the library default is FULL too, so the red cannot fail on this build). One hold read per pass plus the re-read in the transaction; the dormant path uses `protected_principals`.
- [x] 11 `tlog_expired` is read as an index and one row at a time; verification loads only ranges with ragged edges; the done transaction deletes the range's `tlog_unreceipted` rows. Test `the_unreceipted_hints_of_an_expired_range_are_deleted`. Red: leave them.
- [x] 12 A full disk is `RotationError::DiskFull` and says nothing was deleted and that space must be freed. Test `a_full_disk_is_named_and_says_nothing_was_deleted`.
- Deleted: the duplicate `sync_dir`, `parse_hash`, the inline hold read of the dormant path and `Verified.head_size`.
