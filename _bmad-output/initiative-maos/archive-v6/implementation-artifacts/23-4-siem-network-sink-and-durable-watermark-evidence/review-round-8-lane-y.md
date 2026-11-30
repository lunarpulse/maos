# Story 23-4 — review round 8, lane Y (network blockers; progress notes, newest last)

Source: `agent://Rev234G7` (round 7). Lane X owns the file-sink removal (export.rs, lib.rs, maos-bin, xtask, docs);
lane Y owns `maos-audit` (segment.rs, insertion.rs), `maos-iac` rotation.rs, `maos-siem` cursor.rs / tls_sink.rs, the
`maos-siem` TLS tests and fixture, and the Y8 documentation.

## Y1 DONE — a pinned exporter read snapshot can no longer stall audit inserts (`maos-iac/.../rotation.rs`)
- Root cause: `delete_sealed_prefix` ran `PRAGMA wal_checkpoint(TRUNCATE)` under the audit writer mutex with the
  connection's busy handler (5 s default). A TRUNCATE checkpoint holds the WAL write lock while it waits for every WAL
  reader; the exporter's live read transaction (BEGIN + registry read, held until the view is dropped) is such a reader, so
  every audit insert queued behind rotation for the whole busy timeout.
- Fix: the checkpoint runs with the busy handler CLEARED (read from `PRAGMA busy_timeout`, set to 0, restored after). A
  reader now makes the checkpoint report busy at once; the WAL is truncated by a later rotation or the automatic passive
  checkpoint (best effort already: only the file-size bound is delayed).
- Test `maos-audit/tests/insertion_reader_23_4.rs::a_pinned_export_snapshot_never_stalls_the_rotation_checkpoint_or_audit_inserts`:
  the adapter is opened with a 120 s busy timeout, `LogView::open_live` pins a read snapshot (BEGIN + registry read), rotation
  runs on a thread and an audit insert on another; both are awaited through channels bounded by a 30 s FIXTURE bound (a miss
  FAILS the test; no assertion is about speed); the reader is released only afterwards.
- Plant `E234-PLANT-Y1` (the busy handler left at 5 s... here 120 s: `busy_timeout(ZERO)` call removed): FAILED at the
  `sealed` assertion (rotation never finished while the snapshot was pinned; 60 s wall). Removed.

## Y2 + Y5 DONE — a pre-scrub sealed view is refused; the retry loop is bounded, visible and recoverable (`maos-audit/src/segment.rs`, `insertion.rs`)
- `open_log_sources_live_with(db, after_list, after_open)` now compares, after the live read transaction began and the
  registry was re-read as its first statement, (a) the registry as `(seq, manifest_sha256)` for every unexpired segment (not
  the sequence set) and (b) the identity of every segment path (dev+inode on Unix, length+mtime elsewhere) taken BEFORE the
  files were opened. A completed re-seal moves the digest and swaps the file; a re-seal caught between the file swap and the
  digest update changes the file: either way the whole open is dropped and retried, so the pre-scrub handle is never read.
  A scrub that completes AFTER the read transaction began is a later state of a consistent snapshot (documented limit).
- Y5: `LIVE_OPEN_ATTEMPTS` (5) is public; exhaustion is a typed error naming the bound (`... (5 attempts; retry later)`) and the
  next tick starts a fresh count. A file that vanished between the list read and the open is a registry change (retry) when
  the registry no longer lists it, and the AC4 refusal when it still does.
- Seam: `LogView::open_live_paused(db, after_list, after_open)` (two callbacks; the one existing caller was updated).
- Tests (`insertion_reader_23_4.rs`): `a_sealed_view_that_predates_a_completed_reseal_is_refused_and_retried` (file replaced AND
  digest moved between open and snapshot: retry, scrubbed body only), `a_moved_manifest_digest_alone_refuses_the_opened_view`,
  `a_replaced_segment_file_alone_refuses_the_opened_view`, `a_registry_that_never_settles_fails_after_the_bound_and_the_next_open_recovers`
  (5 mismatches -> typed error; next open succeeds with ONE open), `a_segment_that_expires_between_the_list_and_the_open_is_retried`,
  `a_missing_file_that_the_registry_still_lists_is_refused_not_retried` (control). One mismatch then success = the digest/file tests.
- Plants (one at a time, each removed): `Y2a` digest ignored -> `a_moved_manifest_digest_alone...` FAILED (`left: 1 right: 2`)
  and the never-settles test FAILED; `Y2b` identity ignored -> `a_replaced_segment_file_alone...` FAILED; `Y2c` both ignored ->
  `a_sealed_view_that_predates...` FAILED (`left: 1 right: 2`); `Y5a` expiry branch always an error -> `a_segment_that_expires...`
  FAILED; `Y5b` expiry branch always a retry -> `a_missing_file_that_the_registry_still_lists...` FAILED (`left: 5 right: 1`).

## Y3 DONE — the cursor's directory-sync barrier (`maos-siem/src/cursor.rs`)
- `CursorStore` now remembers a directory sync is OWED (`Arc<AtomicBool>`, shared by clones): set after every successful rename (`save`,
  `move_aside`) and initially true in each new process. `load`, `save` and `move_aside` first `settle()` it; while the sync fails `load` returns
  `Loaded::Io` (so `siem_cursor_io`, nothing is read, no batch is sent, an idle tick cannot report recovery) and `save` refuses. A failed RENAME
  leaves the barrier untouched (distinguished from a sync-only failure); `barrier_owed()` exposes the state (lane X uses it for the reset-stage
  notes). Applies to TLS and to any future cursor user. A missing directory (NotFound) owes nothing. Seam: doc-hidden `with_dir_sync(DirSync)`.
- Test `tls_sink_23_4.rs::a_cursor_whose_directory_sync_failed_is_not_trusted_until_the_barrier_is_durable`: injected sync failure after the first
  rename; the next tick (idle) fails and retries the sync; with new rows and the sync still failing NOTHING reaches the collector (`fake.drain()`
  empty); after recovery only the two new rows go out and the barrier clears.
- Plants: `Y3a` (`load` skips the barrier) FAILED at the idle-tick assertion; `Y3b` (`save` never marks the barrier owed) FAILED at the first
  tick assertion (the sync never ran, so no failure). Both removed.

## Y4 DONE — the write-phase backpressure witness (`maos-siem/src/tls_sink.rs`)
- `flush` (now doc-hidden `pub`) reports `CloseStage::WriteBlocked` only on TRANSPORT evidence: a write that timed out, a blocking write that
  returned part of its record with the bound over, or (deadline expired between writes) a non-blocking probe that the socket answered with
  `WouldBlock`. An expired deadline alone is never reported. Finding while doing it: the old timeout-at-`arm` path was how the real
  `a_collector_that_stops_reading...` test got its observation; the partial-write rule keeps that test green (verified).
- Tests: `an_expired_write_deadline_alone_is_not_reported_as_a_blocked_write` (client paused before its first write), positive control
  `an_expired_write_deadline_over_a_full_socket_is_reported_as_a_blocked_write`. Plant `Y4` (old behaviour: report at expiry) FAILED the first.

## Y6 (lane X's files) — requested and confirmed by `Lane234X`
- `enterprise_identity.rs`: completed batches published from the `Err` arm (`failure.tick.batches`); `export.rs::reset()` reports journaled /
  moved-aside / rename-FAILED / directory-sync-owed stages (uses `CursorStore::barrier_owed()`). I did not edit those files.

## Y7 DONE — test oracles
- Fixture (`tests/support/fake_siem.rs`): `Gate::wait()` returns `Open | TimedOut | Aborted`; every gate wait that is not `Open` ends the connection
  with a DISTINCT event (`GateTimedOut` / `Aborted`), never `Acked`/`Unacked`; teardown ABORTS the gates (it no longer opens the ack gate);
  a failed alert write is `AckWriteFailed { bytes }` and `Acked` is sent only after the whole alert was written; handshake-hold and stop-reading
  gate timeouts are `GateTimedOut` (they were `Unacked`). New test `tearing_the_fixture_down_never_releases_a_held_acknowledgement`; plant
  (`abort` opens the gate) FAILED it.
- AC1a: `every_row_arrives_octet_counted_and_is_the_legacy_file_line_plus_external_id` compares the TLS frames (minus the additive
  ` externalId=`) with the lines the REAL `forward_to_file` branch writes for the same rows, and asserts the file lines carry no `externalId`.
- Plaintext: `a_plaintext_listener_sees_a_client_hello_and_no_frame` drains the connection to a clean EOF (the peer ends its side after the first
  flight; capture bounded at 1 MiB; a read error or timeout FAILS) and asserts over all captured bytes. Plant (a plaintext write after the
  handshake attempt) FAILED it.
- Production connect proof: Linux-only (`#[cfg(target_os = "linux")]`, the test does not exist elsewhere); saturation requires timeouts specifically
  (any other probe error panics); failing to saturate FAILS the test (missing evidence is red); the delivery runs on a thread under a 45 s outer
  deadline (`recv_timeout`; a miss fails with "NOT bounded by the connect budget"). No plant (a failing plant needs the 45 s deadline; disclosed).

## Y8 DONE — documentation
- D-23-4-16 A and D-23-4-17 A recorded in RELEASE-HOLDS (23-4.i and 23-4.j; new row 23-4.l for the checkpoint, the re-seal view and the cursor barrier),
  ADR-051 amendment, runbook ENT-1 §6 (new bullet), and both `run-maos.md` copies (bounded-delivery wording: TLS close is not an acknowledgement, a
  crossed close can lose the last batch, a frame over 1 MiB goes alone, every wait is bounded, nothing makes an audit write wait).
