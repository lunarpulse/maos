---
id: '2B2'
type: story
title: "Expiry verifies against a signed root before it deletes"
parent: epic-36-evidence-core
covers: [E36-REQ-38, E36-REQ-39, E36-REQ-97, E36-REQ-98, E36-REQ-122, E36-REQ-146, E36-REQ-147, E36-REQ-148, E36-REQ-149, E36-REQ-166, E36-REQ-167, E36-REQ-189, E36-REQ-190, E36-REQ-191]
invariants: [INV-4, INV-5, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md]
after: ['2A', '2B']
refined: true
hitl: false
risk: high
---

# Expiry verifies against a signed root before it deletes

## Description

Replaces unlink-first expiry with one durable state machine that verifies before it deletes. An expiry archives and checks the segment manifest, recomputes every leaf of the range against a covering signed root, stores the proof material, and only then signs an expiry receipt inside one authorising transaction that re-reads holds and open erasures. The unlinks follow, the registry and the sealed ids are released in one transaction, and a hold that appears after the authorising transaction does not stop recovery. A destructive step refuses when `synchronous` is below FULL.

## Requirements

- **E36-REQ-38 — Verifiable after expiry:** WHEN a sealed segment expires, the Host shall keep the tree data that later checkpoints need to verify every remaining row.
- **E36-REQ-39 — Expiry is covered:** WHEN the Host expires a sealed segment, the Host shall first hold a signed checkpoint covering that segment.
- **E36-REQ-97 — Expiry receipt content:** The Host shall sign an expiry receipt binding range, row count, segment manifest digest, node digest, `keep_days` and time.
- **E36-REQ-98 — Evidence survives expiry:** The Host shall keep the signed manifest and the expiry receipt after it removes the segment.
- **E36-REQ-122 — Expiry waits for backfill:** The Host shall defer expiry until backfill completes.
- **E36-REQ-146 — Leaves checked before unlink:** Before any unlink, the Host shall verify every leaf of the range, edges included, against a covering signed root.
- **E36-REQ-147 — Proof material kept:** The Host shall store exact proof material for each retained checkpoint size inside an expired range.
- **E36-REQ-148 — Manifest archived:** The Host shall archive and verify the segment manifest before any unlink.
- **E36-REQ-149 — A new hold stops expiry:** IF a hold exists before the authorising transaction, THEN the Host shall stop the expiry.
- **E36-REQ-166 — Synchronous check:** Before any unlink, the Host shall check that `PRAGMA synchronous` is FULL.
- **E36-REQ-167 — Sealed ids released:** The Host shall release the sealed-id rows with the registry update.
- **E36-REQ-189 — Authorising transaction:** Before an expiry, the Host shall re-read holds and open erasures inside one durable authorising transaction.
- **E36-REQ-190 — Late hold:** IF a hold appears after the authorising transaction, THEN recovery shall still finish the expiry.
- **E36-REQ-191 — No unlink without an archive:** IF the archive is missing or mismatched, THEN the Host shall unlink neither source.

## Acceptance from the design

- **States.** `tlog_expired.state` runs `prepared`, `receipted`, `unlinking`, `done`; pending operations run before ordinary candidates. Eligibility, checked first: a whole segment whose newest row is older than `keep_days`, `backfill_done`, a signed head covering it, the evidence key present, `synchronous` FULL, no continuity break (E36-REQ-39, -122, -166).
- **`prepared` verifies before anything is deleted.** Copy the manifest to `segments/expired/<seq:010>.manifest.json` (fsync file and directory) and check that its SHA-256 equals the registry digest and that its signature verifies (E36-REQ-148). Recompute every leaf of the range, ragged edges included, from rows and salts, and build the root of the covering signed head from those leaves, the stored `tlog_node` values and the nodes and tiles of earlier expiries; it must equal the signed root, else `retention_nodes_mismatch`, the segment stays, the archived copy is removed and nothing was unlinked (E36-REQ-146).
- **Rows that were scrubbed.** A row of the range that carries a `tlog_shred` row is rebuilt from the stored commitment and the replacement leaf data, never from a deleted salt.
- **Proof material.** Store the range's canonical maximal aligned nodes and, for each retained checkpoint size `m` inside the range, the canonical maximal aligned tiles of `[range start, m)` and `[m, range end)`, with no cap. For size 3 inside an aligned block of 1,024 these are `[0,2) [2] [3] [4,8) [8,16) ... [512,1024)` (E36-REQ-38, -147).
- **`receipted` is the one authorisation to delete.** One `BEGIN IMMEDIATE` transaction on the adapter's connection, with the global hold store attached, re-reads legal holds and open erasures; if none names the segment it signs the expiry receipt (range, row count, manifest digest, `nodes_sha256`, `keep_days`, `now_ns`, `signed_at_size`), stores nodes and tiles, sets the state and appends the `audit.segment.expired` journal row; a failed journal write fails the step. A hold that exists before this transaction stops the expiry; a hold that appears after it does not, and recovery finishes (E36-REQ-97, -149, -189, -190).
- **`unlinking`.** A missing or mismatched archive prevents both unlinks. The segment file is removed (NotFound tolerated); the original manifest is removed only when the archived copy exists and its digest equals the receipt; on retry a missing source is accepted only when the destination matches (E36-REQ-191).
- **`done`.** One transaction marks the registry row expired, executes `DELETE FROM transparency_log_sealed_ids WHERE segment_seq = ?` and deletes the range's salts, shred rows and scrub receipts (E36-REQ-167).
- **Kept for ever.** The archived manifests in `segments/expired/`, the expiry receipts and the `tlog_node` rows. The journal row is telemetry, never evidence, and may expire (E36-REQ-98).
- **Durability.** Before any unlink the Host reads `PRAGMA synchronous` on the writing connection and refuses below FULL with `retention_durability`; after the receipt it forces `wal_checkpoint(FULL)`; it fsyncs the archived manifest and its directory before an unlink (E36-REQ-166).
- **Waiting and refusing.** Expiry waits for `backfill_done` and for a covering signed head; with no evidence key the segment is skipped with `retention_key_missing`; a continuity break stops it (E36-REQ-122).
- **Dormant store.** While no `tlog_state` exists the segment is not covered by a head and no tree data exists to keep; expiry keeps today's order and results, with one addition that needs no tree: the `synchronous` check (`retention_durability` below FULL). It archives nothing and signs nothing (decision of 2026-12-25). The covering-head clause of E36-REQ-39 and every tree step apply from activation on.
- **Failure-mode row.** `docs/controls/failure-modes.toml` gets the `audit_retention` control, `failure_mode = closed`, with the codes `retention_nodes_mismatch`, `retention_key_missing`, `retention_durability` and a named test for each fault in the contract's list (hold unreadable, hold acquired while pending, no key at expiry, kill at each expiry state, manifest source missing at `unlinking`, damaged salt or ragged edge, partially backfilled segment, two-generation expiry, reseal rename boundaries, durability below FULL).

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (fail closed), `INV-10` (compatibility)
- Must not change: Behaviour while the store is dormant: the same segments expire at the same ages with the same journal row; the floor value stays the one story 36.5 changes.
- Must not change: Held segments: a segment that holds a frame of a legal-held principal or of a principal with an open erasure is never expired.
- Must not change: The tree: expiry changes no leaf and no signed head; a head signed before the expiry still verifies after it.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| Kill at each state (E36-REQ-146, E36-REQ-189, E36-REQ-190) | Active test store; kill the process after `prepared`, after `receipted`, in the middle of `unlinking` and before `done`; restart | Recovery resumes by state; the range is never broken (every row of the range is either still readable or covered by a stored receipt and nodes); exactly one `audit.segment.expired` row; the registry, the sealed ids and the files agree after `done` | Fault-injection test per state. Planted red: unlink before the receipt transaction commits: the kill after `prepared` loses the segment and the test fails |
| E36-REQ-148, E36-REQ-191 | Delete the source manifest while `unlinking`; separately delete the archive; separately alter one byte of the archive | A missing source is accepted only when the archive matches; a missing or mismatched archive prevents both unlinks and both files remain | Test over the unlink step. Planted red: unlink the segment file first and check the archive afterwards: the file is gone and the test fails |
| E36-REQ-146, `retention_nodes_mismatch` | Damage one salt of the range; damage a stored ragged-edge node; damage a `tlog_node` | `retention_nodes_mismatch` before either unlink, the segment and its manifest still present, the archived copy removed | Test per damage. Planted red: skip the whole-range recomputation: the damaged range is receipted and the test fails |
| E36-REQ-149, E36-REQ-189, E36-REQ-190 | Place a legal hold (live store and attached global store) before the authorising transaction; place one after it | A hold before stops the expiry and the segment is kept; a hold after it does not stop recovery and the expiry finishes | Test with an injected hook inside the authorising transaction. Planted red: re-read holds before the transaction and not inside it: the late-hold case flips and the test fails |
| E36-REQ-38, E36-REQ-147 | A retained head of size 3 inside an aligned block of 1,024; then expire the segment | The stored tiles are exactly `[0,2) [2] [3] [4,8) [8,16) ... [512,1024)`; the root of the size-3 head and a consistency proof from it to a later head rebuild from stored data alone and verify with `maos_tlog::verify_consistency` | Unit test over `tlog_expired.tiles`. Planted red: cap the tiles at ten nodes: the proof no longer rebuilds and the test fails |
| E36-REQ-38 (two generations) | Expire the adjacent segment after the first; retain a head inside each range | The second expiry builds the covering root from the first expiry's stored nodes and tiles; both retained heads still rebuild; the data is enough for the bundle exporter of story 36.3 | Two-generation test on the store. The full export and verify of two generations runs in story 36.3's journey step |
| Scrubbed rows in a range | Scrub a leafed row of the range, then expire | The range verifies using the saved commitment from `tlog_shred` and the replacement body; the salt is gone and is not needed | Test. Planted red: require the salt: the expiry aborts with `retention_nodes_mismatch` and the test fails |
| E36-REQ-167 | Expire a segment that has `transparency_log_sealed_ids` rows | The rows of that segment are deleted in the same transaction that marks the registry row expired; other segments' rows stay | Test on the done transaction. Planted red: delete the ids in a separate transaction: a kill between leaves ids pointing at a removed segment and the test fails |
| E36-REQ-166 | Open the writing connection with `PRAGMA synchronous = NORMAL`; run an expiry | `retention_durability` and no file touched; at FULL the expiry proceeds and the receipt is forced durable with `wal_checkpoint(FULL)` | Test. Planted red: remove the check: the NORMAL case unlinks and the test fails |
| E36-REQ-39, E36-REQ-122 | A segment with no covering head; a backfill not done; no evidence key; a continuity break | Each waits or is skipped with its state (`retention_key_missing` for the key); no file is touched | Test per condition. Planted red: drop the backfill wait: expiry runs mid-backfill and the test fails |
| E36-REQ-97, E36-REQ-98 | Inspect the expiry receipt and `segments/expired/` after `done` | The receipt text is `maos.receipt.expiry.v1` with the contract's fields in order and a valid signature; the archived manifest is kept and its digest equals `manifest_sha256` | Frozen-text test against the contract. Planted red: swap two receipt fields: the signature check or the grammar test fails |
| Dormant parity | The existing expiry tests (`audit_rotation_22_6`, `two_host_delegation_2b`) on a dormant Host | Same segments expire at the same ages; only the durability refusal is new | Existing tests unchanged plus one dormant test. Planted red: run the tree steps on a dormant Host: the test finds a `tlog_*` table |
| Control row | `cargo xtask check-failure-modes` | The `audit_retention` row exists, is `closed`, lists its codes and names a test that exists for each fault in the contract list | Gate run. Planted red: name a missing test: the gate fails |

Verify: Run the expiry fault-injection tests and see a kill at each state recover without a broken range, a missing source manifest and a missing or mismatched archive prevent both unlinks, a damaged ragged edge or salt end in `retention_nodes_mismatch` before either unlink, a hold before the authorising transaction stop the expiry and a hold after it not, and `retention_durability` refuse below FULL.

## Code grounding

Opened in `/mnt/build/wt/36.2A` (HEAD `b6a9613a`, stories 36.1, 36.2-A and 36.2-C merged; uncommitted edits in `maos-tlog` and `log_connection.rs` were present when read, so lines in those files may move); lines are those of that tree on 2026-12-25. Where this story adds code the list names the file to create.

- `crates/maos-iac/src/adapter/transparency_log/rotation.rs:1042-1114` `expire_segments`: today it filters candidates at `:1051-1057`, scans bodies for held principals with `segment_mentions` (`:1116`) outside any transaction, journals `audit.segment.expired` at `:1082`, unlinks at `:1092`, then marks the registry row (`:1103`) and deletes the sealed ids (`:1107`). It becomes the state machine; the order is reversed.
- `rotation.rs:26` `KEEP_FLOOR_DAYS` (90; story 36.5 changes it), `:34` `DAY_NS`, `:28` `SEGMENT_EXPIRED_INTENT`, `:171-195` `SegmentRef` and its file names, `:375` `segment_registry`, `:411-420` `open_segment`, `:623` `journal`, `:634` `gate()`, `:647` `rotation_due`.
- `crates/maos-iac/src/adapter/transparency_log.rs:2559` `outstanding_forget_intents`, `:2972` `list_legal_holds`, `:2982` `read_legal_holds` (reads the attached `maos_host_global` store), `:2834` `attach_global_legal_holds`, `:2065` the live scrub's hold re-read inside its `IMMEDIATE` transaction: the pattern the authorising transaction copies; `:776` the `transparency_log_sealed_ids` table.
- `crates/maos-cli/src/audit_rotation.rs:196` `tl.expire_segments(days, now)` inside `rotate_once`, `crates/maos-bin/src/audit_rotation.rs:114` `check_once` and `:145` `spawn_rotation_task`: the callers (policy tick and `maosctl audit rotate`); `crates/maos-bin/src/audit_rotation.rs:96` `ensure_sealer`.
- `crates/maos-tlog/src/schema.rs:78-89` `tlog_expired` (columns `nodes`, `tiles`, `receipt`, `state`); `store.rs:142` `leaf_kind`, `:177` `locate`, `:199` `LeafSource`, `:206` `StoreNodes` (store-backed `NodeSource`); `tree.rs:189-197` `AlignedNode` and `aligned_decomposition`; `proof.rs:10` `NodeSource`, `:103` `consistency_proof`, `:185` `verify_consistency`; `store.rs:40`, `:46` `charge_row` and `release_row`; `state.rs:50` `read_state` for `backfill_done` and the signed size.
- `crates/maos-audit/src/evidence_key.rs:87-110` `EvidenceKey::sign_raw` and `sign`: the receipt signature; `crates/maos-tlog/src/signer.rs:36` the `Signer` trait with `Purpose::Receipt { kind: "expiry" }`.
- `docs/controls/failure-modes.toml` (rows are `[[control]]` tables with `tests`, `fault_injection`, `owner`; the last E35 row is at `:224`) and `xtask/src/check_failure_modes.rs`: the new `audit_retention` row; `docs/errors/error-catalog.json` and `xtask/src/check_error_catalog.rs`: the three codes.
- `crates/maos-bin/tests/audit_rotation_22_6.rs:847` and `crates/maos-bin/tests/two_host_delegation_2b.rs:1968-1983`: existing expiry tests that must pass unchanged on the dormant path.
- New: a module `crates/maos-iac/src/adapter/transparency_log/expiry.rs` (or the builder's name) holding the state machine, so `rotation.rs` takes only the dispatch (shared-file rule); the proof-material helpers belong in `crates/maos-tlog/src/store.rs` or a new `maos-tlog` module, not in `maos-iac`.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-6--retention-expiry-and-the-disk-bound-ad-30 (C-6, AD-30)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-2--tree-store-cycle-backfill-and-append-path-cost-ad-26 (C-2, AD-26)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-10--mutation-protocol-erasure-hardening-and-publication-ad-35 (C-10, AD-35)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (retention, receipts.expiry)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.2-B2.
- Decision (operator, 2026-12-24): OD-15 A: backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story.
- Decision (Winston, architect, 2026-12-25, contract v1.6.0 `story_rulings_v1_6_0.r5_dormant_expiry`; Sofia's proposal confirmed, with one correction: the dormant path adds only the `synchronous` check and does NOT archive the manifest, because the archive seq belongs to `tlog_expired`, which does not exist before activation; a segment expired before activation becomes a reason-1 gap at backfill): E36-REQ-39 and the contract's eligibility list require a covering signed head, and E36-REQ-133 and -134 require that a dormant Host keep its earlier means. A dormant Host has no head, so read literally no segment could ever expire before story 36.2-D. Proposed: the covering-head and tree clauses apply once `tlog_state` exists; a dormant Host expires as it does today with the durability check added.
- Decision (architect, 2026-12-25, contract v1.6.0, proposed by Sofia and confirmed): the architecture acceptance row asks for a 'two-generation expiry export and verify' here, but no exporter exists before story 36.3. This story proves the stored proof material with the tree crate's own proof functions; the end-to-end export and the verifier's verdict run in the 36.3 journey step 'simulated-clock two-generation expiry'.
- Decision (architect, 2026-12-25, contract v1.6.0, proposed by Sofia and confirmed): the contract's lane list gives this story the `audit_retention` row, while E36-REQ-13 (one row for each control) is owned by story 36.2-D. This story lands the `audit_retention` row and its tests; 36.2-D lands `checkpoint_coverage` and closes E36-REQ-13 when both rows exist.
- The `done` transaction deletes scrub receipts of the range from the store; the receipts leave the bundle with the range, which an expired range replaces with one range record and an expiry receipt. The scrub evidence for rows inside an expired range is gone by design (the range is `expired`, not `scrubbed`).
- Assumption: `BEGIN IMMEDIATE` on the adapter's connection takes the write lock on the attached global hold store too, so a hold placed through another connection serialises with the authorising transaction. The existing live scrub relies on the same behaviour (`transparency_log.rs:1986-1990` comment); the hold test in this story proves it for expiry.
- Assumption: the expiry receipt's `now_ns` and `keep_days` are the values the policy tick passed, not the clock read again; the receipt prints them and the verifier shows them as signed.
- The dormancy ruling above is confirmed (2026-12-25); the plan checkpoint no longer waits on it.
