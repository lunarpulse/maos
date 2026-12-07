---
title: 'SIEM network sink and durable watermark'
type: feature
ticket: 4
created: '2026-11-30'
status: done
baseline_revision: 'be4a6ac6bd8ce42cd46c5fb836058ae1dad9ffcb'
route: full
route_source: auto
risk: high
review: 'Independent second-family (Claude) reading review of the uncommitted candidate on 2026-12-06, after GPT-family reviews on 2026-11-30 and 2026-12-05; AI-agent review only, no re-execution on the frozen tree yet. See Code Review.'
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# SIEM network sink and durable watermark

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** A post-validation batch can disclose pre-forget data after completion. Gap dedupe retains unbounded raw transition JSON. The network sink also lacks current closing evidence.

**Approach:** Fence forget completion with nonblocking handoff; bound and digest dedupe state; prove the scoped original criteria and remaining release gates on the final revision.

## Boundaries & Constraints

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. Broader collector interoperability beyond the recorded rsyslog witness, landing-time final-tree hash and re-execution, and integrated stripped size remain deferred. The 2026-12-06 in-tree ceiling of 48,836,277 B supersedes the older 41,943,040 B ceiling; it is not an integrated-binary measurement.

**Always:** RFC 5425 TLS, operator-only CA roots, vetted addresses, TLS-only `externalId`; preserve original AC1–AC9 and later rulings. No WAL read mark or lock over network I/O. Tests deterministic and macOS-portable; one negative plant at a time, restore before the next; no retry-to-green. Independent GPT review required; Claude supplementary. Merge only after v1.1.0 tag and other release gates; hosted runs after tag. Record exact SHA, commands, results and limitations.

**Never:** Change legacy file append, process-local watermark or format; claim TLS close proves application receipt or storage; relabel design defects as features. D-23-4-16 accepts crossed-close limitation; D-23-4-17 allows a singleton through 1 MiB, not above, and requires exact backlog.

## I/O & Edge-Case Matrix

| Scenario | State | Expected behavior | Failure |
|---|---|---|---|
| Forget | Completion after projection, before handoff, including live-only scrub | No stale frame or cursor advance; retry reads scrubbed data | Fail closed |
| Already dispatched | Handoff precedes forget completion | No remote retraction claim | Preserve remote-forget limit |
| Gap retry | Journal committed, cursor save or directory sync fails; row sealed | One gap even after restart | Retain key while durability uncertain |
| Retirement | Durable cursor progress or reset | Reclaim unreachable keys without breaking replay | Preserve keys needed on recovery |
| Sink trouble | No peer close, blocked write, oversize row, or missing segment | No false cursor advance; exact retained backlog where available | Typed failure; missing segment is not a gap |

</frozen-after-approval>

## Code Map

- `crates/maos-siem/src/export.rs` — `drive` validates a materialized `LogView`, then calls `deliver`; the intervening race is open.
- `crates/maos-audit/src/insertion.rs` and `crates/maos-audit/src/segment.rs` — live views and sealed generation checks; sealed identity misses live-only scrubs.
- `crates/maos-bin/src/enterprise_identity.rs` — `append_raw_row` atomically journals the gap and stores raw JSON in unbounded `siem_journaled_gaps`.
- `crates/maos-siem/src/tls_sink.rs` — bounded TLS transport; keep I/O outside the fence.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-audit/src/insertion.rs` and the actual forget-completion path — coordinate a completion epoch/fence across live and sealed scrubs; compare the captured epoch atomically with nonblocking handoff relative to forget completion. Do not hold it over TLS or blocking queue operations.
- [x] `crates/maos-siem/src/export.rs` and `crates/maos-siem/src/tls_sink.rs` — connect the fence to real dispatch; discard stale materialization without cursor movement, preserve bounded buffering, and release the view before transport.
- [x] `crates/maos-bin/src/enterprise_identity.rs` and cursor integration — replace raw keys with a versioned domain-separated cryptographic digest of the canonical transition; retain atomic journal/key commit. Safely retire keys only after durable progress, handling restart, reset and existing raw keys; do not evict replay-relevant state.
- [x] `crates/maos-audit/tests/insertion_reader_23_4.rs`, `crates/maos-siem/tests/export_core_23_4.rs`, `crates/maos-siem/tests/tls_sink_23_4.rs`, `crates/maos-bin/tests/siem_network_23_4.rs` — deterministically exercise both fence orderings, the post-validation race including live-only scrub, and the matrix; cover crash, rename, directory sync, sealed retry, digest privacy, reset and long sequences.
- [x] `crates/maos-siem/tests/tls_sink_23_4.rs` — literal additive `webpki-roots` plant observed red against the configured-root oracle and restored; see the verification record. The previous extra-anchor surrogate is insufficient.
- [x] Record rotation checkpoint, cursor directory-sync and write-backpressure evidence. Historical receipt B (2026-12-01: `audit_rotation_22_6` 15, `siem_network_23_4` 39); the local final-edit rerun is recorded below.
- [x] Record audit-key set/unset evidence on the final edit; see the verification record.
- [x] Map original scoped AC1–AC9 to recorded local results and outstanding final-tree obligations below; the map does not claim deferred proof passed.
- [ ] Record real collector product/version, configuration, framing and close behavior. Limited local witness only (rsyslog 8.2504.0 loopback, one batch per driver); see D-23-4-18.
- [ ] Obtain macOS runtime evidence and final stripped-size evidence against the applicable ceiling (last measured on the 2026-12-01 tree).
- [ ] Obtain independent GPT review and resolve findings; after the tag obtain hosted and final release/size evidence before merge. Update operator docs if claims change.

**Acceptance Criteria:**
- Given a batch and a forget completing after validation but before handoff, when dispatch proceeds, then neither sealed nor live-only pre-forget bytes reach the sink, the cursor stays, and retry sends only the scrubbed form. Given handoff wins, when forget completes, then already-handed-off bytes are not claimed retractable.
- Given a committed gap and failed or uncertain cursor persistence, when the row is sealed and retry or restart occurs, then exactly one gap is journaled. Given durable progress and repeated transitions, when cleanup runs, then obsolete keys are bounded without breaking replay, reset or raw-key migration.
- Given inspection of the dedupe store, when a gap is journaled, then its key is a domain-separated digest rather than gap JSON; identical transitions dedupe and distinct transitions remain distinct.
- Given the final revision, when scoped AC1–AC9 and the listed blockers are exercised, then checkpoint, directory-sync recovery and actual write-backpressure witnesses pass. Given literal additive roots, when the oracle runs, then it fails before the plant is removed.
- Given a real collector, when frames are delivered, then evidence records interoperability and close behavior without claiming application receipt. Given current macOS and size evidence, post-tag hosted results and resolved independent GPT review, when release gates are met, then merge may proceed after the tag.

## Implementation Notes

- Local base: `f3296e3309af234e8ea0da30f0c2bff5fa836c0c` (merged main before local edits). The approved baseline above remains the original planning anchor.
- The daemon shares a per-log forget fence across live rewrites and sealed reseals. TLS prepares its buffer before a nonblocking ownership handoff and writes outside the fence. The file sink is unchanged; no remote retraction or cross-process fence is claimed.
- The gap row and a versioned digest commit together. Only durable, validated cursor coverage retires keys; a reset keeps unresolved keys. Migrated legacy keys still dedupe but cannot use up the admission limit for new keys.

## Plan Change Log

- Operator approved parallel local development. Cargo runs serially with a branch-isolated target. Hosted dispatch, paid work and release actions are not authorized by this plan.

## Review Triage Log

- Preliminary independent GPT static review: canonicalized DB-file aliases to share the fence; separated migration history from the pending-key cap; made a durable parked-gap cursor trigger retirement on both live and quiesced inputs. Test-infrastructure review: bounded the alert-readiness wait; the actual daemon governed-read witness already exists in `main.rs` and was included in the focused check.

## Verification

From this branch's repository root:

- Local prefix: `env -u CI -u GITHUB_ACTIONS -u MAOS_AUDIT_KEY CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<branch-isolated target>`. Append `--locked --offline` to each Cargo check.
- `cargo test -p maos-audit --test insertion_reader_23_4`; `cargo test -p maos-domain --lib forget_fence`.
- `cargo test -p maos-siem --features tls-sink --lib --test export_core_23_4 --test tls_sink_23_4`.
- `cargo test -p maos-bin --test siem_network_23_4 --test audit_rotation_22_6`; `cargo test -p maos-bin --bin maos story_13_5a`. The network fixtures explicitly exercise the audit-key modes.

Historical Linux receipts **before the review repairs**: insertion reader 21 passed (18 s); domain fence 5 (4 s); SIEM lib 13 and export core 12 (14 s invocation); TLS integration 37 (6 s); audit rotation 15 and SIEM composition 37 (46 s invocation); daemon governed-read seam 4 (6 s). These are not the repaired snapshot's proof.

- External: broader real-collector evidence, macOS, stripped size, reviewer re-execution and post-tag hosted proof remain separate gates. Missing evidence is not a pass.

### Verification record (2026-12-06)

Orchestrator-observed in the local verification run (hosted CI not run), after the final edit: audit reader **36 passed**; `forget_fence`, SIEM TLS **40 passed**, `export_core`, bin `siem_network` and `audit_rotation` (unkeyed and keyed), uninstall keyed, `story_13_5a`, env-contract, `check-enterprise-identity`, and ticket tree all passed. The identity gate passed after the orchestrator added `cursor_rename: None` under cfg `online-adapters` to the `build_runtime` test initializer in `enterprise_identity.rs`. Counts for the other checks and a final-tree patch hash were not supplied.

H2 (including the `webpki-roots` dependency edge) and P1–P4 were run in place, one at a time, restored, and each was observed red on its intended test. No oracle value or P5 result was supplied. Hosted/macOS legs and post-tag acceptance items were not run. D-23-4-18 was ruled A on 2026-12-06: document the visible, non-self-healing stall without a code change.

Supersedes the migrated plan, not its frozen evidence: [v6 story](../../../archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark.md) and [v6 evidence index](../../../archive-v6/implementation-artifacts/23-4-siem-network-sink-and-durable-watermark-evidence/README.md).

### Original scoped AC mapping

Local results below are orchestrator-observed local runs (hosted CI not run); MET-LOCAL is limited to the named local evidence, not exact-landing-revision proof. The frozen original and its file-sink scope cut and later rulings govern. The landing tree needs a recorded patch hash and re-execution, independent exact-revision review, hosted/macOS legs, and an integrated stripped-size measurement.

| AC | Status | Recorded evidence or deferred obligation |
|---|---|---|
| AC1 | DEFERRED | `tls_sink_23_4` (40 passed) and `siem_network_23_4` passed locally; literal additive-root H2 went red and was restored. No final-edit result was supplied for the separately required vetted-address counter plant; final-tree hash binding and re-execution remain open. |
| AC2 | DEFERRED | `export_core_23_4` and `tls_sink_23_4` passed locally, including the named close/cancellation witnesses and P1–P4; the required advance-before-ack plant and timestamp-watermark plant lack a supplied final-edit result. Final-tree hash binding and re-execution remain open. |
| AC3 | MET-LOCAL | `insertion_reader_23_4` (36 passed), `export_core_23_4`, and `siem_network_23_4` passed locally; the historical evidence index identifies the late-insert, ordering, rowid and cursor-identity witnesses. Landing hash binding and re-execution remain open. |
| AC4 | MET-LOCAL | `siem_network_23_4` and `audit_rotation_22_6` passed locally with audit key set and unset; `insertion_reader_23_4` passed locally. Landing hash binding and re-execution remain open. |
| AC5 | MET-LOCAL | `tls_sink_23_4`, `export_core_23_4`, `insertion_reader_23_4`, and `story_13_5a` passed locally; the exporter-level blocked-write control passed and the evidence index identifies the held-handshake governed-read witness. Landing hash binding and re-execution remain open. |
| AC6 | MET-LOCAL | Keyed `maos_uninstall_16_4` and `siem_network_23_4` passed locally; the latter includes the named certificate/key boot-refusal witnesses in Code Review. Landing hash binding and re-execution remain open. |
| AC7 | MET-LOCAL | `check-env-contract` and `siem_network_23_4` passed locally, the latter with audit key set and unset; file append remains the scoped legacy behavior. Landing hash binding and re-execution remain open. |
| AC8 | DEFERRED | `check-enterprise-identity` passed locally, including its SIEM gate; the historical evidence index records the wire canary and fault-inject twin, but no final-edit fault-inject result was supplied. Final-tree hash binding and re-execution remain open. |
| AC9 | DEFERRED | The evidence index records ADR-051, release-hold and runbook updates; final landing-order integration and exact-landing-tree review remain outstanding, as do post-tag merge and hosted release gates. |

## Code Review

### 2026-11-30

**Changes required; do not land or close.** Four independent GPT review lenses inspected `f3296e3309af234e8ea0da30f0c2bff5fa836c0c` plus tracked working changes. Seven focused local invocations passed 72 cases; the enterprise-identity gate timed out (45 s, exit 124). Candidate whitespace check flagged ADR-051's EOF. This historical review is not final-tree, hosted or release proof.

- [x] [Review][Patch] Isolate audit and cursor paths and refuse collisions [`crates/maos-siem/src/cursor.rs:108`]. Witness: `export_core_23_4` `each_database_owns_its_own_cursor_and_the_canonical_one_keeps_its_name`, `a_database_named_like_a_cursor_is_refused_without_touching_it`, `an_audit_database_at_the_cursor_path_is_refused_by_every_operation`. Repaired in source; local final-edit run recorded above, with hash binding still open under H1.
- [x] [Review][Patch] Use the canonical SQLite WAL path for the legacy snapshot [`crates/maos-bin/src/enterprise_identity.rs:929`]. Witness: `siem_network_23_4` `the_file_sink_exports_a_live_log_whose_extension_is_not_sqlite`.
- [x] [Review][Patch] Bound simultaneous sealed-segment handles [`crates/maos-audit/src/segment.rs:712`]. Witness: `insertion_reader_23_4` `many_sealed_segments_are_delivered_and_counted_within_a_bounded_handle_count`, `the_live_view_over_many_segments_stays_bounded_and_validates`, `a_cursor_that_skips_many_older_segments_never_opens_them`.
- [x] [Review][Patch] Create fresh exclusive cursor temporary files [`crates/maos-siem/src/cursor.rs:209`]. Witness: `export_core_23_4` `save_uses_a_fresh_exclusive_temporary_and_leaves_no_residue`.
- [x] [Review][Patch] Purge only this database's generated cursor residues [`crates/maos-bin/src/purge.rs:339`]. Witness: `maos_uninstall_16_4` `relocated_audit_db_purge_removes_only_its_own_generated_cursor_family`, `override_audit_db_under_maos_home_is_enumerated_and_removed` (both also cover the released v1.0.0 snapshot shape after the M3 repair).
- [x] [Review][Patch] Enforce certificate/key pairing across credential stores [`crates/maos-bin/src/main.rs:4025`]. Witness: `siem_network_23_4` `boot_refuses_a_conflict_and_a_stray_client_key_and_names_no_value`, `boot_refuses_a_client_certificate_without_a_usable_key_and_boots_with_one`, `boot_refuses_an_orphan_client_key_in_the_encrypted_file_store`.
- [ ] [Review][Patch] Require a peer close to satisfy the absolute deadline and cancellation guards [`crates/maos-siem/src/tls_sink.rs:371`]. Witnesses `a_close_deadline_that_expires_mid_send_does_not_advance_the_cursor` (with exact backlog), `a_parsed_peer_close_that_loses_to_cancellation_does_not_advance_the_cursor`, `a_stop_raised_after_the_peer_close_is_parsed_never_accepts_the_close`; P1–P4 observed red and local final-edit TLS passed. Independent disposition remains open.
- [x] [Review][Patch] Do not write TLS data after a write timeout [`crates/maos-siem/src/tls_sink.rs:566`]. Witness: `tls_sink.rs` unit tests `a_successful_write_followed_by_deadline_expiry_does_not_imply_backpressure`, `a_bound_that_crosses_the_deadline_starts_no_socket_write`; SIEM lib passed in the local final-edit run.
- [x] [Review][Patch] Handle shutdown cancellation without entering an unbounded backlog count [`crates/maos-siem/src/export.rs:481`]. Witness: `insertion_reader_23_4` `a_long_count_is_exact_across_chunks_and_stops_when_cancelled`, `stopping_between_overlapping_sources_does_not_open_the_next_file`, `a_stop_never_turns_a_conflicting_overlap_into_a_count`; `tls_sink_23_4` `a_cancel_stops_an_export_stuck_in_a_held_handshake`.
- [x] [Review][Patch] Bound cursor parsing allocation and stream its fingerprint [`crates/maos-siem/src/cursor.rs:148`]. Witness: `export_core_23_4` `an_oversized_cursor_file_is_rejected_and_fingerprinted_without_being_held`.
- [x] [Review][Patch] Use delivery's insertion/frame identity for exact backlog [`crates/maos-audit/src/insertion.rs:374`]. Witness: `insertion_reader_23_4` `an_identity_held_by_two_sources_with_one_frame_is_counted_once`, `a_conflicting_identity_makes_the_count_unknown_not_a_number`.
- [x] [Review][Patch] Report the exact readable backlog after oversize refusal [`crates/maos-siem/src/export.rs:470`]. Witness: `tls_sink_23_4` `the_singleton_ceiling_is_inclusive_and_an_oversize_frame_stops_the_cursor` (`buffered == Some(2)`); reader side `a_stored_row_above_the_batch_ceiling_stops_the_cursor_with_an_exact_backlog`; both suites passed locally after the final edit.
- [x] [Review][Patch] Align operator records with the same-process forget handoff boundary [`RELEASE-HOLDS.md:240`]. Static reading of rows 23-4.a–l; no executable witness.
- [x] [Review][Patch] Gate the network cursor and driver with the online sink [`crates/maos-siem/src/lib.rs:22`]. Witness: compile shapes (file-only and offline composition checks, Receipt A); one dead-code warning remains (LOW).
- [x] [Review][Patch] Bound and reap the daemon child in boot tests [`crates/maos-bin/tests/siem_network_23_4.rs:1352`]. Static reading of the bounded polling loop; not re-read beyond it `[UNVERIFIED]`.
- [x] [Review][Patch] Bound fake-collector writes and teardown [`crates/maos-siem/tests/support/fake_siem.rs:369`]. Witness: `tls_sink_23_4` `tearing_the_fixture_down_never_releases_a_held_acknowledgement`.
- [ ] [Review][Patch] Bind final proof to the repaired revision and keep historical receipts separate. OPEN (H1): local final-edit results are recorded above, but a final-tree patch hash was not supplied.

**Not accepted as patch findings:** The absent-anchor case is a documented lineage limit under D-23-4-07 A, not a conflicting present anchor. Distinct hard-link paths to one DB were not established for the supported daemon composition; no such alias guarantee is claimed. D-23-4-16 A and D-23-4-17 A are unchanged.

Before landing, the repaired tree still owes broader real-collector evidence, macOS, stripped size, and final post-`v1.1.0` hosted evidence; the configured-root plant is recorded above.

### Repaired snapshot — awaiting independent GPT re-review

Bound historical snapshot: base `f3296e3309af234e8ea0da30f0c2bff5fa836c0c` plus patch SHA-256 `65610567f8b7ef05f8771194b4e9e557f0c93ca13ea035815b3b7c3fa5947823` (excluding this later plan note). Subsequent F07 witnesses and local final-edit results are recorded below and above, respectively; the original review verdict stays open. The unchecked review rows above denote pending disposition, not a request to reimplement the repairs.

Historical repaired Linux receipts: insertion reader 34, SIEM lib 14, export core 19 and TLS 37 passed. Carry-forward receipts for unchanged inputs: `maos` bin 39, uninstall 25, SIEM composition 39, file-only and offline composition compile checks. Later local receipts: audit rotation 15, SIEM composition 39, and stripped size 39,419,032 B (41,943,040 B ceiling).

The attempted `an_in_budget_write_over_a_full_socket_is_reported_as_a_blocked_write` control failed and was removed, not repaired. The existing exporter-level blocked-write control remained and passed. The no-sink build also warned that `project_network_syslog` was unused. The independent reviewer must dispose of the remaining coverage and interoperability questions.

The retained rsyslog 8.2504.0 loopback witness (`imtcp`, octet counted) ran one batch per driver: `ossl` closed cleanly and the cursor advanced; `gtls` stored the frame without `close_notify` and the cursor did not advance. This proves neither an application-level receipt nor broader collector interoperability. D-23-4-18 A now records the limit in the release hold and runbook.

Outstanding: exact-tree independent re-review, final-tree hash binding and re-execution, macOS runtime evidence (local cross-check stopped in `ring`'s C build), integrated landing size and final post-tag hosted evidence. The configured-root plant and `check-enterprise-identity` results are recorded above. Local-evidence closure is not a proof waiver, release claim or landing approval.

### 2026-12-05 independent GPT re-review and bounded-count correction

`SiemSnapshotReview` (GPT-6.2 Astra) accepted F01–F08 and F10–F17 to the stated evidence limits, including driver-specific collector wording, and identified an F09 cancellation gap while counting overlapping segments. The count now checks cancellation before source activation/refill and exits as cancelled at the next read boundary, never with a partial number. A duplicate conflict actually detected before cancellation remains an error. If cancellation interrupts a not-yet-compared group, it takes precedence over further work; it is not a clean backlog verdict. No API or TLS timing changed.

The first revised test kept an already-cached SQLite file handle, so unlink did not force a missing-file control; the initial run exposed that fixture defect. The corrected regression uses fresh views and two overlapping sealed files; it asserts that an uncancelled read reaches the missing second source, while cancellation after opening the first avoids it. Offline SIEM checks: insertion reader **5**, TLS cancellation **2**. The named exporter backlog caller checks passed **2**. `RELEASE-HOLDS` now states the exact retained one-batch rsyslog outcomes per driver, not application-level receipt.

At this review point the race of an already-parsed peer close against deadline or cancellation lacked a dedicated F07 exporter receipt; later witnesses and local results are recorded below and above. Final platform/hosted evidence remains open. Status stays `in-review`.

Independent GPT final disposition: F09 accepted on the corrected source and fresh-view regression; the earlier concern about continuing in-memory comparisons after cancellation was withdrawn. F07's separate coverage obligation remains.

### 2026-12-05 F07 local cancellation witness

After a valid peer close is parsed, the exporter rechecks cancellation immediately before the durable cursor save. The hermetic TLS fixture cancels in that interval: the collector receives three frames, the cursor does not exist, and a subsequent tick resends the same frame IDs before saving it. This proves the cancellation path, not an additional deadline-race or real-collector outcome.

Offline `tls_sink_23_4` filtered to `a_parsed_peer_close_that_loses_to_cancellation_does_not_advance_the_cursor`: 1 passed. `export_core_23_4`: 19 passed. Formatting check passed for the three changed Rust files. Exact-candidate independent review, remaining platform/landing evidence, and the recorded release tag constraint still apply. No CI or live collector was run.

Independent GPT-family source review accepted the pre-save cancellation amendment: without the recheck the error code could still be cancellation on a later loop iteration, but the cursor-absence assertion would fail. Stop observed before save does not retract already received frames or interrupt a save already in progress.

### 2026-12-06 F07 deadline-race witness

**The race to witness.** The close phase of `TlsSink::send` starts a deadline (`timeouts.close`) after our `close_notify` is flushed; the collector's own `close_notify` is the only acknowledgement. If that deadline has already expired when the sink decides the outcome, the collector's close, even if it is on the wire or already parsed, must not count as the acknowledgement: the delivery returns the typed `siem_sink_no_close_notify`, the durable cursor is never written for a frame whose delivery was not confirmed in time, and nothing leaves the backlog, so the next run resends exactly the same frames and only then commits. The earlier cancellation witness proves the stop-flag path only; it never lets a deadline expire, so it cannot see the case where the deadline check is missing or ordered behind the peer-close acceptance (F09 covers only cancellation in the backlog count and is unrelated to this check).

**Seam added (smallest available).** The close phase read `Instant::now` directly, so expiry could only be forced by sleeping. `TlsSink::with_close_clock` (`#[doc(hidden)]`, test seam, default `Instant::now`) now supplies the two reads in that phase: the deadline start and the expiry check. The check was rewritten from `remaining(close).is_none()` to the equivalent `close <= self.close_now()`. No API, timeout value or production behaviour changes; the default clock is `Instant::now`.

**Witness (revised after review).** `a_close_deadline_that_expires_mid_send_does_not_advance_the_cursor` in `crates/maos-siem/tests/tls_sink_23_4.rs`. A first version keyed the clock on read count and expired at loop iteration 1, where no close had been parsed, so a reordering (peer-close branch before the deadline check) stayed green; the independent reviewer found this. The seam therefore also adds `CloseStage::PeerCloseParsed`, fired right after `process_new_packets()` reports the peer close and before cancellation/deadline classification. The injected clock returns a fixed base until that hook fires and base plus one hour afterwards, so the deadline expires after the close is parsed and before it is classified. The test asserts `siem_sink_no_close_notify`, that `PeerCloseParsed` fired and `PeerCloseAccepted` did not, that the cursor file does not exist, that the collector received 3 frames, and that a fresh run resends the same frames and then creates the cursor. No elapsed-time assertion; the tick runs on a worker awaited with a 20 s bound. Removing the deadline check or moving it after the peer-close branch was observed red in the local plant runs; the inference that the loop returns `Ok` remains `[INFERENCE]`.

**Subsequent local result.** The final-edit TLS suite passed and the swap plant was observed red; see the verification record. Status stays `in-review`.

### 2026-12-06 Independent review (second-family reading review)

Reviewer `E234Review` (Claude family, read-only; no cargo, test or build command run) read the uncommitted candidate on base `f3296e3309af234e8ea0da30f0c2bff5fa836c0c`. It is a reading review and does not replace the reviewer re-execution the proof contract requires (`docs/testing/proof-contract.md`, "Review re-execution (AC5)"). The review report itself lives outside the repository and is not reproduced here.

**Verdict.** Not acceptable yet; no code defect found that breaks the durability invariant. By reading: the cursor is written at exactly two sites in `crates/maos-siem/src/export.rs` (after a journaled expiry gap, and after an acknowledged batch behind a cancellation recheck); the sink classifies cancellation and the close deadline before a parsed peer close can count; a 1 MiB singleton is admitted inclusively and anything larger stops the cursor with an exact backlog; the trust store is built from the operator bundle alone. What blocks acceptance is evidence, not source.

**HIGH findings**

| ID | Finding | Disposition |
|---|---|---|
| H1 | Acceptance receipt binding (F17) | OPEN. Local final-edit results are recorded above; a final-tree patch SHA-256 was not supplied and independent re-execution remains outstanding. |
| H2 | Literal additive `webpki-roots` plant (AC1 "proven red") | Observed red on its intended oracle and restored, including the dependency edge; see the verification record. |

**MEDIUM findings**

| ID | Finding | Disposition |
|---|---|---|
| M1 | F07 deadline witness lacked the exact-backlog assertion and the sink-level cancellation variant | Tests added; local final-edit TLS passed and P1–P4 were observed red and restored. Independent disposition remains open. |
| M2 | A collector that never answers the close (retained rsyslog `gtls` witness) stalls export at the first batch and the consumer re-sends it every 60 s and on every nudge, with no backoff | D-23-4-18 ruled A: documented visible, non-self-healing limit; no code change. |
| M3 | `maos purge` stopped listing leaked file-sink snapshots written by released v1.0.0 (`<stem>.siem-snapshot-<pid>-<seq>.sqlite`) | Repaired in source; the two purge ownership tests cover the stem form and look-alike negative controls. Keyed uninstall passed in the local final-edit run. |
| M4 | The reader-side oversize branch (`insertion.rs` `read_window`, `hard_limit && meta.bytes > max_bytes`) had no witness | `a_stored_row_above_the_batch_ceiling_stops_the_cursor_with_an_exact_backlog` covers it alone and behind small rows; `export_core` passed in the local final-edit run. No P5 result was supplied. |
| M5 | The four-file pointer hash that 23.3 consumes does not bind the reader (`insertion.rs`, `segment.rs`, `siem_cursor.rs`) or the fence (`maos-domain`) | OPEN, operator decision on what the hash may claim. Not edited here |
| M6 | The plan did not reflect its dispositions | Done in this revision: rows ticked with witnesses, execution rows split, frontmatter `review` filled. F07 and F17 stay open |

LOW findings, not actioned here: `project_network_syslog` is not feature-gated (dead-code warning without `tls-sink`); a stale comment at the TLS suite's snapshot helper says the daemon exports a quiesced snapshot (it uses `run_tick_live`); first enable on a log with N expired segments journals N `siem.gap` rows (worth one runbook sentence); the reset dedupe is an unindexed scan on reset only; peak batch memory is about twice the 1 MiB ceiling; no certificate revocation checking is configured and no record claims it; a changed endpoint leaves the old sink's pending gap keys until `MAX_PENDING_GAP_KEYS`.

Test-quality notes from the review: `a_widened_root_store_is_detected_by_the_ca_only_witness` never calls production code and is only a labelled control; `the_root_store_holds_exactly_the_anchors_of_the_configured_bundle` compares counts, so a plant that builds a second, wider store for the verifier would evade it; `every_wait_is_bounded_and_a_held_collector_never_moves_the_cursor` uses real 300 ms budgets (false red possible on a loaded runner, never a false green); the `127.0.0.2` refusal expectation is unverified on macOS `[INFERENCE]`.

### Operator decision rows

| ID | Question | Options and consequences | Recommendation |
|---|---|---|---|
| D-23-4-18 | Collector never answers our `close_notify` (rsyslog `gtls` stored the frame without it) | **RULED A, 2026-12-06:** accept and document the limit; no code change. Export stalls after the first batch and resends it every 60 s and on nudges without backoff. `siem_sink_no_close_notify` makes the stall visible, but it is not self-healing. Up to 512 duplicate rows per attempt can accumulate without a lifetime bound. | A; release-hold row 23-4.c and the operator runbook carry the boundary. |

### Final-tree verification commands

For the orchestrator, on a frozen tree. Record the patch SHA-256 first (`git diff HEAD` plus untracked files), and the four-file pointer hash. Never run `git checkout`, `git stash` or `git restore` on this uncommitted candidate; restore plants only from hashed copies. Prefix `P` is the local prefix from "Verification": `env -u CI -u GITHUB_ACTIONS -u MAOS_AUDIT_KEY CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<branch-isolated target>`; every command also takes `--locked --offline`.

1. `P cargo test -p maos-audit --test insertion_reader_23_4` (36 expected per the review) and `P cargo test -p maos-domain --lib forget_fence`.
2. `P cargo test -p maos-siem --features tls-sink --lib --test export_core_23_4 --test tls_sink_23_4`. TLS must report at least 39 passed; the file now holds 40 `#[test]` functions (39 reviewed plus `a_stop_raised_after_the_peer_close_is_parsed_never_accepts_the_close`) `[INFERENCE from a source count]`. Export core gains `a_stored_row_above_the_batch_ceiling_stops_the_cursor_with_an_exact_backlog`.
3. `P cargo test -p maos-bin --test siem_network_23_4 --test audit_rotation_22_6`, run twice: once as written (key unset) and once with `MAOS_AUDIT_KEY` set to a random 0600 key (drop `-u MAOS_AUDIT_KEY` and export it for that run only).
4. `P cargo test -p maos-bin --bin maos story_13_5a` and `P cargo test -p maos-bin --test maos_uninstall_16_4` (the purge ownership tests of M3 are in this file).
5. `P cargo run -p xtask -- check-enterprise-identity --json` with a time budget above 45 s (the earlier attempt hit 45 s, exit 124); run it with `timeout 900` or longer and record the verdict. Also `check-env-contract`, and the compile shapes without `tls-sink` and without `online-adapters`.

**Plant H2 — literal additive `webpki-roots` (AC1 "proven red").** Hash and copy first: `crates/maos-siem/src/tls_sink.rs`, `crates/maos-siem/Cargo.toml`, `Cargo.lock`; keep the copies in a `mktemp -d` directory outside the tree and record each SHA-256.
- Mutation, file `crates/maos-siem/src/tls_sink.rs`, function `root_store`: after the bundle loop, keeping the configured anchors and the `anchors == 0` refusal, add `roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());`. In `crates/maos-siem/Cargo.toml` add one pinned dependency line (`webpki-roots = "=0.26.11"`) and add the matching one-line edge in the `maos-siem` stanza of `Cargo.lock`; no new package enters the lock (0.26.11 is already locked for other crates). Run with `--offline --locked`.
- Must go red: `the_root_store_holds_exactly_the_anchors_of_the_configured_bundle`, at its first assertion; the left value becomes `1 + TLS_SERVER_ROOTS.len()` instead of `1`. Record the observed left value.
- Stay green, and record them as green: `a_server_certificate_from_another_ca_is_refused_and_the_bundle_is_the_only_root` (the fixture CAs are not public roots, so behaviour cannot see additive public roots) and `a_widened_root_store_is_detected_by_the_ca_only_witness` (it builds its own widened `ClientConfig` in the test and never calls production code, so no production change can turn it red). This is why the earlier extra-anchor surrogate is insufficient.
- Restore: copy the three files back from the hashed copies, re-verify the three SHA-256 values and the tree hash, then re-run the oracle green.
- Residual to state: the oracle counts the roots of the store returned by `client_config_pinned`; a plant that builds a second, wider store for the verifier would evade it.

**Plants for F07 (one at a time, each restored from a hashed copy before the next).** Target tests: `a_close_deadline_that_expires_mid_send_does_not_advance_the_cursor` and `a_parsed_peer_close_that_loses_to_cancellation_does_not_advance_the_cursor`.
- P1, `crates/maos-siem/src/tls_sink.rs`, `TlsSink::send` close loop: move the `if close <= self.close_now() { return Err(no_close_notify) }` check behind the `if peer_closed { ... return Ok(()) }` branch. Expect the deadline test red at `expect_err` `[INFERENCE: the loop returns Ok, the tick saves the cursor]`.
- P2, same function: delete the `if close <= self.close_now()` check. Expect the same test red at `expect_err` `[INFERENCE]`.
- P3, `crates/maos-siem/src/export.rs`, `drive`: delete the `if cancel.load(Ordering::SeqCst) { return Err(ExportError::Cancelled); }` recheck that precedes `after = last.insertion_id;`. Expect `a_parsed_peer_close_that_loses_to_cancellation_does_not_advance_the_cursor` red at its cursor-absence assertion; the plan cited only a source argument for this until now.
- Optional P4 for the new test: delete `self.check_cancel()?` in `TlsSink::send` just before the close-deadline check. Expect `a_stop_raised_after_the_peer_close_is_parsed_never_accepts_the_close` red on the `accepted` assertion `[INFERENCE]`; the export-level recheck alone would still keep the cursor, which is why that test also asserts `PeerCloseAccepted` is never seen.
- Optional P5 for M4: in `crates/maos-audit/src/insertion.rs` `read_window`, replace the `return Ok((Vec::new(), true))` / `break` of the `hard_limit && meta.bytes > max_bytes` branch by skipping that row. Expect `a_stored_row_above_the_batch_ceiling_stops_the_cursor_with_an_exact_backlog` red `[INFERENCE]`. Deleting the branch outright would not turn it red, because `project_network_syslog` in `export.rs` refuses the same row later with the same code; the test pins the no-skip invariant, not the branch.
