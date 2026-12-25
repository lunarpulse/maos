---
title: "Epic 36 Evidence core — epic technical design"
template: arch-epic
label: "Epic Technical Design"
version: 1.6.2
amended_v1_6_2: "v1.6.2 (2026-12-25), the operator's ruling OD-16 applied by story 36.6-B: new principal.forget and principal.forget.intent rows carry no principal id; the id is held in the log's forget_open table until the completion row deletes it; existing rows and the disclosure texts for them stay. Rulings in contract.yaml story_rulings_v1_6_2."
category: delivery
status: final
created: "2026-12-23"
updated: "2026-12-24"
code_revision: bb3b83bf
amended_v1_6_1: "v1.6.1 (2026-12-25), one ruling from 36.2-B's reader audit: a full-body scrub keeps `intent` on a kind 7 `lifecycle.load` row so the forget's admission owner map still meets it; a scrubbed frame can no longer be retracted (a claim-row limit). No fixture byte, encoding, receipt text, verifier class or exit status changes."
amended_v1_6_0: "v1.6.0 (2026-12-25), after the seven remaining stories were refined and 36.2-A was built: the architect's rulings on the contradictions between the stories, the contract and the code (contract `story_rulings_v1_6_0`, C-12 below): one opener defined in `maos-tlog`; `tlog_op` as the one table a dormant Host may hold; a sealed scrub checks its key first and keeps its requests and markers inside the protocol; expiry on a dormant Host; replay's `--trust`, stderr labels and breaking v1 exit; a steady cycle with a backlog above 16 windows uses the backfill gap; the journey's CI home. No fixture byte, frozen encoding, receipt text, verifier class or exit status changes."
amended_v1_5_1: "v1.5.1 (2026-12-24), the last pass before the fixture freezes, after two reviews of the first verifier build: tar and tar.gz members stop at 8 GiB - 1; the strict JSON-lines form binds the producer and the verifier reads any valid JSON; the index witness list and `created_at` are checked; a backfill receipt's `gaps_sha256` is always compared; a range is accepted if any matching receipt passes the manifest checks; the key-bound sentence is corrected; one rule each for a manifest signature entry's algorithm, `signatures: null`, a bare float, a payload form and a reason-2 gap beside the id rule; a resume receipt is checked against the head; receipt numbers are capped at 20 digits; 13 fixture cases added. No encoding, signed byte, receipt text, class name or exit status changes."
amended_v1_5_0: "v1.5.0 (2026-12-24), after the append-cost spike of story 36.0 failed for the backfill load: backfill windows start at least 200 ms after the previous window ended (was 20 ms); steady catch-up unchanged; backfill now takes hours for a large log, with its consequences worked out (C-2 `Backfill pace`, C-11, C-12, AD-26); one Host-internal column, `tlog_state.backfill_target_id`; 36.2-A and 36.2-D acceptance rows. No fixture byte, frozen encoding, receipt text, verdict class or exit status changes. Unreviewed; awaits the operator's approval (OD-15)."
amended_v1_4_2: "v1.4.2 (2026-12-24), corrections from the first builders of 36.1, 36.2-C and 36.7; no fixture byte or verdict changes: independence gate wording, the place of the fixture runner, the gzip one-member check and its limit, a clean room of one container per case under two Python versions, the row report of E36-REQ-23 with additive verdict keys, an eighth limit, `head_size` on a late exit 2, the empty `signatures` list, and how release evidence is really generated, listed and verified."
amended_v1_4_1: "v1.4.1 (2026-12-24), before the fixture freezes: rulings on the fixture author's 24 readings and on a blind review. One order of checks; no row, count or resume under a head that was not authenticated and no count under a root that was not reproduced; ids that do not run on have classes; receipts bind log, row id and frame id; the manifest's signed bytes, the note's signature lines, the accepted tar form and the limit flags are fixed; 29 cases added, 22 expected files changed."
amended_v1_4_0: "v1.4.0 (2026-12-23), after story 36.0's pre-freeze gate came back positive: five columns (`from_spirit_id`, `to_spirit_id`, `capability_token`, `intent`, `correlation_id`) move from the clear part of the row leaf into the salted commitment; a full-body scrub rewrites them in the row; the limits of the forget sweep are disclosed, not fixed; record shapes, verdict classes and the byte forms the fixture needs are fixed in the contract. Version ids stay at v1: nothing was issued under the earlier layout."
amended_v1_3_1: "v1.3.1 (2026-12-23): a bootstrap marker separates an interrupted first activation from loss of an established signer state; `resume` leaves a signed receipt (`maos.receipt.resume.v1`), abandoned heads are kept and named, and resuming below the latest head needs an explicit flag."
amended_v1_3_0: "v1.3.0 (2026-12-23), final text pass: signer state without a registry digest and with a database copy compared at the signed size; resume and key rotation; exit 3 whenever the backfill boundary is above 0; one durable deletion authorisation; one lock order; durable reseal inputs; stale contract keys removed; per-story acceptance table."
amended: "v1.2.0 (2026-12-23), second corrective pass after three re-reviews: story order makes the tree dormant until the mutation hooks exist (36.2-A dormant, 36.2-B hooks, 36.2-D activation); downgrade is detected, not prevented; signer state kept outside the log database; expiry verifies before it deletes; publication serialised by a named lock; frozen bytes fixed; erasure claim scoped. v1.1.0: threat model, receipts, evidence subkey, 36.2 split."
companions:
  - contract.yaml
sources:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - docs/adr/ADR-072-audit-store-rotation.md
  - docs/controls/failure-modes.toml
  - RELEASE-HOLDS.md
  - crates/maos-audit/src (segment, sealed_export, release_verify, insertion, backup)
  - crates/maos-iac/src/adapter/transparency_log.rs
  - crates/maos-iac/src/adapter/transparency_log/rotation.rs
  - crates/maos-domain/src/lib.rs (forget fence)
  - crates/maos-cli/src/subcommands.rs
  - crates/maos-bin/src (audit_rotation, host_config)
  - crates/maos-domain/src/audit_key.rs
  - schemas/audit-bundle.schema.json
  - tools/verify-audit-bundle
  - .github/workflows (release, container, discipline)
  - packaging/verify-release.py
  - C2SP signed-note v1.1.0 and tlog-checkpoint v1.1.0 (fetched 2026-12-23)
reviewed: "Two rounds of three independent reviews (code and lifecycle, trust, erasure and verifier) on v1.0.0 and v1.1.0. Every blocker and major of both rounds is in the Review resolutions tables. No review of v1.2.0 has run. v1.4.1 answers one fixture author and one blind reader and is itself unreviewed. v1.4.0 (the 36.0 gate result) is unreviewed; its code facts were read on the working tree of 2026-12-23 and nothing was run except the SHA-256 arithmetic of the contract's check vector. Main tested one downgrade behaviour on SQLite 3.46 (INSERT OR REPLACE on an existing id succeeds without the guard function); no other behaviour in this design was run."
---

# Epic 36 Evidence core — epic technical design

## Table of Contents

- [Context and inherited spine](#context-and-inherited-spine)
- [Threat model](#threat-model)
- [Codebase grounding](#codebase-grounding)
- [Story seam contracts](#story-seam-contracts): C-1 to C-12
- [Data schema and migrations](#data-schema-and-migrations)
- [Component and state flows](#component-and-state-flows)
- [AI and probabilistic boundaries](#ai-and-probabilistic-boundaries)
- [Invariants and decisions](#invariants-and-decisions): AD-25 to AD-36, kernel forecast
- [Stack](#stack)
- [Spine impact and deferred](#spine-impact-and-deferred)
- [Story map](#story-map)
- [Story acceptance](#story-acceptance): copy-ready checks per story
- [Review resolutions](#review-resolutions)
- [Open questions](#open-questions)
- [Assumptions](#assumptions)

## Context and inherited spine

Driving ticket: [Epic 36 Evidence core](../epic-36-evidence-core.md). PRD: [epic PRD](../prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md) (128 active requirements as of v1.1.0 alignment, OD-1 to OD-12). Spine: [architecture spine](../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md). Precedent: [Epic 35 design](../../epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md). Shapes: [contract.yaml](contract.yaml).

**Target band.** OKR-2 Passable: the standalone verifier accounts for every position up to the signed size of a real Host run's bundle, off the Host, with append latency and disk growth inside their bounds.

**Settled elsewhere.** Operator decisions of 2026-12-18 and 2026-12-19; spine AD-1, AD-2, AD-8, AD-10, AD-11, AD-15. **Numbering:** AD-25 to AD-36 (AD-34, AD-35 added in v1.1.0, AD-36 in v1.2.0); OD-1 to OD-12 are the PRD's register, OD-13 and OD-14 are added here; ADRs from ADR-079.

## Threat model

A signed head attests what the Host's store described when the head was signed. Four parties:

| Party | Capability |
|---|---|
| **A1** no-key writer | Writes the SQLite files and segments; holds neither the audit seed nor the signer state file. The separation holds only if the database writer and the signer-file owner are **different OS principals**; for a same-user writer A1 is A2. Realistically: another local user, restore tooling, a file-editing mistake |
| **A2** key holder | Holds the audit seed and the signer state: the Host or its operator |
| **A3a** bundle editor | Alters a bundle after export |
| **A3b** supplier | Supplies the trust file, the bundle as a whole, or the verifier itself |

**What each verdict holds against.** "Holds" means the verifier gives a non-pass for an attempt by that party.

| Claim | A1 | A2 | A3a | A3b |
|---|---|---|---|---|
| A row covered by a signed head is unchanged | Holds only through the signer's own record: the signer state (outside the log database) pins the signed frontier, so a reset or re-backfill of the tree store is refused, and an edited row fails at the export recompute. An A1 who also writes the signer state file collapses to A2 | No, unless the auditor holds an earlier head | Holds | Nothing holds |
| A scrub is recorded | Holds: a receipt signed with the evidence subkey is required; markers are not evidence | A2 can issue any receipt | Holds | Nothing holds |
| An expired range is explained | Holds: signed receipt, signed manifest, verified against a signed root before deletion | A2 can expire and sign anything | Holds | Nothing holds |
| **A receipt attests that the Host performed the act, not that the act was authorised.** Forget intents and registry rows sit in the same database, so a party able to induce a forget obtains a validly signed receipt | Limit | Limit | n/a | n/a |
| An expiry respected the retention age | Not checked offline; printed as signed | A2 can sign false times | Holds | Nothing holds |
| Rows below the backfill boundary | Not provable; attested as held at backfill; **verifier exits 3 whenever `leaf_count_at_backfill` is above 0** | Same | Holds | Nothing holds |
| Freshness | No | No | No | No (witness, E37) |
| A change between append and first leafing | No (unsigned window; v1.5.0: for a row appended during a backfill it lasts until the backfill ends) | No | n/a | n/a |
| Origin and log id | A new origin needs an operator action; an A1 that resets the tree store is refused by the signer | A2 can mint one | n/a | Trust on first use |
| **`resume`**: the operator rewinds the signer to a head the database reproduces | Not available to A1 | **A2 can resume to any head the database reproduces and abandon the heads above it**; the receipt `maos.receipt.resume.v1` names the resumed head and the last abandoned one, so an auditor sees it, and an auditor holding an abandoned head sees `inconsistent_head` | Holds (signed receipt) | Nothing holds |
| **A restore of the database and the signer state together (or a snapshot revert of both)** | **Does not hold**: a silent fork under the same origin; only an auditor holding a later head sees it (E37 truncated-tail work). Back up the signer state first, then the database | Does not hold | n/a | n/a |

**Out of band.** Whoever supplies the trust file or the verifier decides the verdict; the onboarding page says to obtain both from a channel the Host does not control and compare the printed key ids.

**Where limits are stated.** The claim row (`RELEASE-HOLDS.md`, C-12) and the verifier's own output (C-5): "signed by the Host's own key", "rows below index N held as at backfill", "consistency with an auditor-held head not checked", "origin and log id are Host-chosen", "not externally witnessed", "freshness not established". The erasure limits of C-10 (v1.4.0) are stated in the claim row and in the export warning.

## Codebase grounding

Read at `bb3b83bf`; unchanged rows from v1.0.0 and v1.1.0 are kept short. New facts verified in this round are marked (new). Rows marked (v1.4.0) were read on the working tree of 2026-12-23 for the 36.0 gate.

| Seam | Live code | What it means here |
|---|---|---|
| Row shape | 12 data columns plus rowid (`crates/maos-iac/src/adapter/transparency_log.rs:633-646`); SQLite does not enforce storage classes; the segment digest already handles NULL, INTEGER, REAL, TEXT and BLOB (`crates/maos-audit/src/segment.rs:128-161`) (new: REAL) | The leaf encodes every storage class including REAL (AD-25) |
| Id-column writers (v1.4.0, the 36.0 gate) | `correlation_id` is `operator.forget.replay:` plus a SHA-256 over the **forgotten principal** and the reason (`crates/maos-bin/src/operator_door.rs:3041-3051`), looked up again by that key (`:3056-3073`); on an ask it is a digest of the acting operator's key (`directed_task.rs:319-332`). A consent denial row takes `from_spirit_id` from the denied frame's sender and `intent` from the denied envelope (`crates/maos-cohort/src/digest.rs:575-638`). A failed capability verification writes the presented token id (`crates/maos-kernel-core/src/capability/cap_audit/writer_task.rs:49-65`) | Five columns move inside the commitment (AD-25) |
| Scrub write (v1.4.0) | Live: one `UPDATE` sets `payload_redacted` only (`transparency_log.rs:2106-2111`); the body is the kernel tombstone (`:2087-2095`) or, for kinds 28 and 29, the record with the principal's values removed (`:2067-2086`). Sealed: the same two bodies and one `UPDATE` (`rotation.rs:1295`, `:1308`, `:1415`) | A full-body scrub also rewrites the five committed columns (C-10) |
| Forget sweep (v1.4.0) | Selects a row by its **body** (`instr` on the payload, or kinds 28 and 29) and excludes five intent classes (`transparency_log.rs:2409-2411`); certification and the sealed path apply the same exclusions (`erasure_sweep.rs:321-333`, `rotation.rs:1122`, `:1207-1216`). Partial indexes on the forget intents (`transparency_log.rs:668-671`); rotation floor (`rotation.rs:704-745`) | Excluded rows are never scrub targets; an id only in a header column is a disclosed limit (C-10) |
| Insertion id | Rotation keeps rowids and cuts below the high-water row (`rotation.rs:1-12`, `:755-845`); `VACUUM INTO` preserves rowids (`crates/maos-audit/tests/insertion_reader_23_4.rs:46-74`) | Position derives from the insertion id; the head size is the **leaf count**, not a rowid |
| Writers | `FairMutex` per adapter instance (`transparency_log.rs:846`, `:975`); each process has its own; second process may write (`:14-30`, `:1136-1157`); ordinary open sets WAL only (`:1154`) | Cycle ownership needs a database-scoped lock (AD-26) |
| Scrub, live | `write_erasure_body` (`:2023-2143`) | Receipt in this transaction |
| Scrub, sealed | `reseal_segment` takes the sealer first and fails `Unsealed` before any mutation (`rotation.rs:1399`); then copy, `UPDATE`, manifest, journal, rename file, rename manifest, registry (`:1405-1459`) | A sealed scrub with no key is refused up front, as today (AD-35) |
| Rotation | `rotation_due` counts used pages of the whole database (`:646-672`) | Counter over all evidence tables (AD-26) |
| Expiry | Candidate loop opens the segment before the unlink (`:1075-1101`); unlinks file and manifest, then updates the registry; deletes `transparency_log_sealed_ids` rows in the same transaction (`:1092-1116`) (new) | State machine; sealed-id delete kept (AD-30) |
| Old-binary expiry | Journals, unlinks files, **then** the guarded registry update (`:1083-1111`) | A trigger fires after the files are gone: downgrade is detected, not prevented (AD-36) |
| Forget fence | In-process, "non-linearising early look" (`crates/maos-domain/src/lib.rs:150-167`) | Not sufficient for publication (AD-35) |
| `secure_delete` | Appears nowhere | Opener chokepoint (AD-35) |
| Signing | `sign_manifest`, canonicalisation by struct (`segment.rs:266-271`, `:322-332`; `sealed_export.rs:632-650`); no `deny_unknown_fields` | Dual-write is compatible |
| Release | As v1.0.0 (`release.yml:331-352`, `:440-466`) | Unchanged |

## Story seam contracts

Twelve contracts; [contract.yaml](contract.yaml) holds exact shapes.

### C-1 — What a leaf commits to (AD-25)

- **Tree.** RFC 6962 / 9162 over SHA-256. Leaf index from 0 in insertion order; a leaf is a **row leaf** or a **gap leaf**. **The head size is the leaf count.** With ids 1 to 100 expired before the upgrade and id 101 live, the tree has two leaves (a gap, a row) and the size line says 2 while `leafed_through_id` is 101; the target id is never written into a note.
- **Row leaf (v1.4.0).** `leaf = SHA-256(0x00 || row_v1)`. `row_v1` is, in this order: the 8 ASCII bytes `MAOSROW1`; `u64be(insertion_id)`; **six clear columns as typed values** in `transparency_log` column order (`frame_id`, `timestamp_ns`, `spirit_pid`, `boot_nonce`, `kind`, `origin`); and then the commitment as **32 raw bytes with no tag and no length: the one exception to typed values** (a BLOB tag and length would give every row a different leaf). With a 16-byte `frame_id` and five INTEGER columns `row_v1` is 118 bytes. Typed values: `0x00` NULL; `0x01 || i64be` INTEGER; `0x02 || 8 bytes IEEE-754 big-endian bit pattern` **REAL** (lossless; JSON carries `{"real_bits": "<16 hex>"}`); `0x03 || u64be len || bytes` TEXT (raw bytes); `0x04 || u64be len || bytes` BLOB; each value is encoded in the storage class the database holds. Fixed fields are length-checked (`frame_id` a 16-byte BLOB, `salt` 16, `pc` 32), violation is `format`.
- **Commitment (v1.4.0).** `pc = SHA-256("maos.tlog.payload.v1" || 0x00 || salt(16) || typed(from_spirit_id) || typed(to_spirit_id) || typed(capability_token) || typed(intent) || typed(correlation_id) || typed(payload_redacted))`: the 20 ASCII bytes of the tag, one zero byte, the 16 raw salt bytes, then **the five committed columns and the payload as typed values** in `transparency_log` column order. After the fixed 37-byte head every element carries its own tag and length and nothing follows the payload, so the framing is unambiguous. The salt is random per row and kept only in the tree store. The value is still called the payload commitment and written `pc`; it now commits to six values. **Version ids stay at v1** (`MAOSROW1`, `maos.tlog.payload.v1`): no head, bundle or fixture was issued under the v1.3.1 layout, so there is no earlier v1 to read and no compatibility handling. The contract holds one worked vector (`leaf_and_tree.check_vector`).
- **Why five columns moved (the 36.0 gate; architect decision).** v1.3.1 ruled that a column found to carry a principal id moves inside the commitment before the fixture freezes. Story 36.0 traced every writer and found: `correlation_id` is a digest of the **forgotten principal** on the forget completion row and of the acting operator on an ask; `from_spirit_id` and `to_spirit_id` can hold a **peer-supplied alias the Host never configured** on a consent denial row, and `intent` the denied envelope's string; `capability_token` holds the **presented** bytes, not issued ones, on a failed verification (sites in Codebase grounding). The rule named three columns. **Moving `intent` and `capability_token` as well is an architect decision that goes beyond it** (Winston, 2026-12-23), on the same principle: neither column has a guarantee that its bytes are Host-minted and impersonal, the format is frozen at exit, and the commitment costs nothing while a row is unscrubbed (its record ships the salt and all six values and the verifier recomputes it). `kind` stays clear as the closed event class. **The cost:** for an erased row an auditor can no longer verify those five columns; what stays verifiable is the position, `frame_id`, the time, `spirit_pid`, `boot_nonce`, `kind`, `origin`, and that a signed scrub receipt names the commitment.
- **Gap leaf.** `SHA-256(0x00 || "MAOSGAP1" || u64be(after_id) || u64be(last_id) || u8(reason) || evidence(32))`; reason 1 `expired_before_tree`, reason 2 `unexplained`.
- **Immutable.** A scrub changes no leaf and no head; a saved head stays consistent (E36-REQ-29).
- **Scrub** (live): one transaction: read the salt if any; compute `pc` **from the salt and the six committed values as stored before the rewrite**; **insert `tlog_shred(pc)` only if absent** (the commitment is recorded by the first scrub that finds a salt); delete the salt; bump `mutation_epoch` (always); sign the receipt; rewrite the row (the payload always, and on a full-body scrub the five committed columns: C-10); append the marker.
- **Receipt chain.** `scrub_seq` starts at 1 and is contiguous; each receipt carries `pc` (`none` while the row has never been leafed, else the `tlog_shred` value, restated in every later receipt), `replacement_sha256`, and `prev_replacement_sha256` (`none` for seq 1). A series may start with `pc = none` and later carry a `pc`; the verifier uses the highest `scrub_seq`, requires the series to be contiguous from 1 and the chain to link.
- **Record shapes and payload states (v1.4.0).** A row record is a **salt record** (`salt`, the five committed columns, `payload`) or a **`pc` record** (`pc` and `payload`, **none of the five committed columns**); any other shape is `format`. `original`: salt record, no receipt, leafed after the first checkpoint. **`held_at_backfill`**: salt record, no receipt, index below `leaf_count_at_backfill`: the six committed values are as held at backfill, which may be a pre-upgrade redaction, not necessarily original content. `replaced`: salt record whose latest receipt has `pc = none`: the row was scrubbed before it was leafed and was leafed as the scrub left it. `erased`: `pc` record whose latest receipt carries that `pc`.
- **Verdicts.** For every row the leaf recomputed from the seven clear fields and the commitment (recomputed from a salt record, taken from a `pc` record) must equal the shipped leaf, else `row_mismatch`. `verified` for `original`, `held_at_backfill`, `replaced`; `scrubbed` for `erased`. A `replaced` or `erased` row also needs `SHA-256(payload) == replacement_sha256` of its latest receipt (else `row_mismatch`). A `pc` record with no receipt series, or whose latest receipt names no `pc` or another one, is `scrub_unrecorded`; a series that is not contiguous from 1, does not link or names two commitments is `chain_link`; a salt record whose latest receipt carries a `pc` is `format`; an id in the keyless hint is `scrub_unreceipted` (the Host recorded a keyless scrub, see below). The precedence of classes is in the contract.
- **Keyless live scrub (OD-13).** The scrub proceeds, no receipt is written, and a row is added to `tlog_unreceipted` in the same transaction; the export ships those ids in `unreceipted.jsonl`, an **unsigned hint** that can only add a failure. A party able to delete the hint can hide the flag; that is stated. A keyless **sealed** scrub is refused before anything changes (C-10).
- **What a scrub leaves (v1.4.0).** In the leaf and in every bundle: `insertion_id`, `frame_id`, `timestamp_ns`, `spirit_pid`, `boot_nonce`, `kind`, `origin`, the `pc` (unopenable once the salt is gone) and the replacement body. **In no bundle exported after the scrub:** the original payload and the original values of the five committed columns of a fully scrubbed row (for the dimensional case see C-10). In the live row and the sealed copy: the replacement body and, after a full-body scrub, the scrub constants of C-10. Kind-11 markers carry `principal_id` today (`transparency_log.rs:2120-2123`): OD-14.
- **Side tables** are outside the tree. **First leafing:** a change before it is invisible (unsigned window).
- **Serves:** E36-REQ-10, -23, -29 to -31, -34, -35, -92, -93.

### C-2 — Tree store, cycle, backfill and append-path cost (AD-26)

- **Tables** (live log database): `tlog_state`, `tlog_salt`, `tlog_shred`, `tlog_gap`, `tlog_node`, `tlog_expired`, `tlog_checkpoint`, `tlog_receipt`, `tlog_unreceipted`, `tlog_op` (durable operation records, C-10). `tlog_node` holds the root of every completed aligned 1024-leaf subtree (about 50 KB per million rows with overhead, kept for ever); leaf hashes are not stored (rejected: about 45 MB per million rows for ever, so bytes grow after expiry).
- **The cycle owner.** Exactly one cycle runs per database: it holds an exclusive `flock` on `<audit dir>/tlog.cycle.lock`. The daemon takes it at start; `export-evidence` and `checkpoint` are door verbs, so a running Host serves them; an offline command takes the lock itself and a second runner gets `checkpoint_cycle_busy`. Appenders and the other writers are not blocked by it.
- **Cycle steps.** (1) Capture the **target id** (highest committed insertion id) at start. (2) Read a window of up to 1024 rows with the raw reader of `maos-iac` (storage classes and raw bytes; sealed rows from registry segment files under the adapter gate, only while the registry is read and the files are opened). (3) Compute outside any lock; rows already leafed but not yet signed **reuse their stored salts**. (4) In **one SQLite write transaction** re-read `leafed_through_id`, `mutation_epoch`, `registry_generation` and the `tlog_op` rows whose id range **overlaps this window**, and install the window only if all are unchanged and none overlap; otherwise discard and redo (three attempts a tick). (5) **Pace (v1.5.0).** In a steady cycle at most one window starts per 20 ms, start to start, as the spike ran it. During a backfill the next window starts at least **200 ms after the previous window ended**; the constants are in the cycle code, not Host keys. (6) When the frontier's leaf count covers the target, sign the note at that **leaf count** and, **in one transaction**, insert the `tlog_checkpoint` row and set `tlog_state.signed_size`, `signed_root` and `signed_frontier`; then write the signer file (C-11). During backfill an intermediate head is published every 100 windows (102,400 rows, about 24 s at the planning pace below).
- **A stalled window is not skipped.** A head covers a contiguous prefix of leaves, so a window blocked by a pending `tlog_op` cannot be passed over to sign a later prefix: windows before it continue and heads are signed up to it; windows after it wait, status shows `degraded_erasure_recovery`, and rows beyond are tail.
- **Rotation trigger.** `rotation_due` subtracts `tlog_state.store_bytes`, a counter of **all** evidence tables (salts, shred rows and receipt bodies, nodes, checkpoints, ops, plus 8 bytes of overhead per row, measured at 1,000,000 rows), maintained in the same transactions. Test: scrub a million leafed rows and the trigger does not move; a small live tail above a large store does not rotate.
- **Backfill** (activation only, C-12): reads in insertion order across segments and the live file; an expired registry row becomes a reason-1 gap leaf, an unexplained id hole a reason-2 gap leaf; at the high-water row it signs **exactly one backfill receipt** and sets `backfill_done`. A fresh Host signs a receipt with `leaf_count_at_backfill = 0` and no gaps. Expiry waits for `backfill_done`. Estimates (not measured): a 10 GB log of about 17 million rows reads once in 20 to 60 s, adds about 400 MB of salts. How long a backfill takes is set by the pace in the bullets below: about an hour for 17 million rows.
- **Append-path cost.** Append is unchanged. A1 (riskiest): window commits at the gaps above (steady 20 ms, backfill 200 ms after a window) keep P50, P99 and throughput inside the bound. The 36.0 spike measures it **with a second process writing and a pinned WAL reader present** and records the effective `synchronous` and `secure_delete`. Lever: a per-window salt key, giving up per-row shredding, with an operator note.
- **Backfill pace (v1.5.0).** The 36.0 spike (commit `98d677e7`, five pairs, the committed harness, `docs/testing/e36-audit-baseline.md`) failed the backfill load at a 20 ms gap: paired regression P50 +24.1%, P99 +41.0%, throughput +20.0% against a limit of 10% (the plain rule would have passed on a baseline spread of 33 to 88%; the paired condition decides). `steady` passed (-3.6%, -4.9%, -5.8%). At that gap the window itself took about 41 ms under the load (read 3 ms, mutex wait 29 ms, transaction 8 ms), so windows ran nearly back to back, about 24 a second and 24,500 windows a run. The same spike code at a 200 ms gap, run as information, stayed inside every bound: medians +2.1%, +18.3%, +7.0% against allowed 35.3%, 80.5%, 46.7%; paired -1.0%, +6.9%, +1.7%; about 4,250 windows a run. **The claim is exactly this: on the measured machine (development workstation, OD-10), with 4 producers, a second writer, a pinned WAL reader and `synchronous` FULL, a window spacing of 200 ms stayed inside the bound. It says nothing about another machine, disk or heavier writer.** The measured spacing was start to start; the rule is a gap after the end, which is the same or lighter per window (`[INFERENCE]`) and which does not fall back to back windows when the mutex wait grows. 36.2-D measures the real rule.
  | Rows to backfill | Windows of 1,024 | At the 200 ms floor (5,120 rows/s) | Planning, 241 ms a window (about 4,250 rows/s) |
  |---|---|---|---|
  | 1,000,000 | 977 | 3.3 min | 3.9 min |
  | 17,000,000 | 16,602 | 55 min | 67 min |
  | 56,000,000 | 54,688 | 3.0 h | 3.7 h |

  An idle Host is somewhat faster than planned and never faster than the floor. The figures are estimates from one session, not guarantees; the status shows the measured rate.
- **What the operator sees during a backfill (v1.5.0).** Status `degraded_backfill` with `backfill_progress` (`leafed_through_id`, `backfill_target_id`, rows done, rows a second over the last 100 windows, estimated seconds left). No export: `checkpoint_backfill_incomplete`, naming the progress, after the door verb's own wait (never a wait of hours); before the first head `evidence_export_no_head`. Expiry waits for `backfill_done` (harmless: keep days are at least 184 and the wait is hours); the disk bound does not hold until it ends. Rotation is not deferred: a rotation changes `registry_generation` and discards at most the window in flight. **Rows appended during the backfill stay unleafed until it ends**, because a head covers a contiguous prefix; their unsigned window (C-1, threat table) lasts for the backfill's length, hours for a log of 56 million rows. This is disclosed in the claim row and is the price of the pace; it does not change a head, a receipt or a verdict.
- **Heads, restart and the target during a backfill (v1.5.0).** The first head is signed after 100 windows, or at the target if sooner: within about 25 s of activation for any log; a fresh Host (target 0) signs its backfill receipt and first head in its first cycle. Intermediate heads follow every 100 windows (about 24 s; 547 heads for 56 million rows, each about 8 ms of transaction and 22 ms of signer file in the spike, kept 7 days then one a day). `tlog_state.backfill_target_id` is written in the transaction that creates `tlog_state`: the highest insertion id present at activation, 0 for a fresh Host. The backfill ends and the one backfill receipt is signed when `leafed_through_id` reaches it; `leaf_count_at_backfill` is the leaf count at that point, so rows appended later are leafed after the receipt and fall above the boundary. A restart **before the first head** (signer phase `bootstrap`) loses at most 100 windows: the half-built store is discarded and rebuilt (C-11). A restart **after it** resumes at `leafed_through_id` up to the target; windows leafed after the last head reuse their stored salts; nothing already leafed is read again and a backfill is never repeated.
- **No faster path for an idle Host (v1.5.0 decision).** A gap that shrinks while no append waited for the mutex in the last N windows would bring 56 million rows from about 3.7 h to roughly half an hour on an idle Host, and would need: a mutex-wait counter in the adapter's append path, N windows of detection lag during which appends meet the failing 20 ms load, a transition between two paces that the spike never measured, and its own paired measurement with a load that switches. It is not adopted: the backfill blocks only export and expiry, neither of which is urgent, and a fixed gap is one constant with one measurement. A first head within about 25 s needs no faster path either. The rule is `window_gap.no_idle_shortcut` in the contract.
- **Steady catch-up after a long backfill (v1.6.0).** A backfill of hours leaves a backlog: at 130 appends a second after 3.7 hours, about 1,700 windows. At the steady gap (20 ms start to start, a window about 41 ms under load) those windows run back to back for about 70 s, which is the load that failed the bound at 20 ms. So a steady cycle whose backlog is more than 16 windows (16,384 ids) paces every window by the backfill gap until the backlog is at most 16 windows, then by the steady gap. The measured steady load left about 2 windows a cycle; 16 is about 8 times that and bounds back-to-back running to about 0.7 s a cycle. The 200 ms gap is the measured one, so the paired benchmark needs no new load; the 36.2-A pace test gains a case and 36.2-D wires the rule into the cycle (a change in `pace.rs` and the mode choice at `cycle.rs`). The operator's OD-15 sentence says steady catch-up stays at 20 ms; that holds for every backlog the measured load produced, and the operator is told of the exception.
- **Durability before destruction.** Before any unlink the Host reads `PRAGMA synchronous` on the writing connection and refuses destructive operations below FULL (`retention_durability`), then forces the receipt durable with `wal_checkpoint(FULL)` and fsyncs the archived manifest and its directory.
- **Crash cases:** as v1.1.0 (tail; atomic window; sign after window; atomic checkpoint insert; disk full).
- **Serves:** E36-REQ-03 to -07, -10 to -12, -38, -85, -86, -117 to -125.

### C-3 — The note, the evidence subkey, key ids, the trust file and the policy (AD-27)

Unchanged from v1.1.0 except:
- **Trust-file `use`** is a non-empty list of `checkpoint`, `receipt`, `manifest`; an empty list, an unknown value or an unknown field is refused. **`use: receipt` covers receipts and the bundle index.** `required_signatures` applies to heads; receipts, the index and manifests each need **one** valid signature from a pinned key of the right use; a threshold of 2 does not protect receipts (stated in the claim row).
- **Key bounds.** `valid_through_size` is a **leaf count**: positions `0 … valid_through_size − 1` are covered, so the inclusive boundary is *leaf index below the bound*. `retired` applies to heads and receipts. Every receipt carries `signed_at_size`, the leaf count of the last head signed when the receipt was signed. The position checked is: for a scrub receipt with a `pc`, the **leaf index** of the row (`index` in `rows.jsonl`, never the insertion id: with ids 1 to 100 compacted into a gap, id 101 is leaf 1); for an expiry receipt, the range's **last leaf index**; for a scrub receipt with `pc = none` (the row was not yet leafed) and for the backfill receipt, `signed_at_size`, whose boundary is *at most the bound*. A receipt that fails is `key_retired`. A retired key stays pinned while receipts it signed must verify; a leaked retired key can forge, for as long as it stays pinned, a scrub receipt with a `pc` and an expiry receipt below its bound (the position is fixed by the bundle), and **a backfill, a resume and a `pc = none` scrub receipt with any content**, because those three declare `signed_at_size` themselves and the check only requires the number not to exceed the bound (v1.5.1; stated in the claim row). Manifest keys carry `retired` and no size bound.
- **Ed25519 loaders:** the Rust trust-file loader also rejects a public key with `y ≥ p`, so the Python and dalek verdicts cannot differ on the vector set.
- **One class for a head (v1.4.1).** A signature line counts when its name and hint match a pinned key with use `checkpoint`; **every other line is ignored**, which is what lets a later witness cosignature ride on the same note; a key counts once however many lines carry it; the verifier does not check the order of lines. No matching line is `key_unknown`; a matching line whose signature fails rejects the note with `signature`; a count below the threshold is `policy_algorithm`, else `key_retired`, else `policy_threshold` (contract `counting.head_policy`). The note grammar is strict and does not look at keys (`parser_strict`).
- **Origins must agree (v1.4.1).** The trust file's origin, the index origin, the origin line of the note and of a `--consistent-with` note, and the `log_id` of every receipt are one value. A difference is `origin_mismatch`, checked before the signature of that object.
- **A refused trust file** is exit 2 with class `input_unreadable` (v1.4.1). An empty `accept_algorithms` list loads and makes every signature fail `policy_algorithm`.
- **The manifest's signed bytes (v1.4.1).** Read from `crates/maos-audit/src/segment.rs:95-124` and `:266-272` and `sealed_export.rs:632-674`: parse the v1 struct (unknown keys dropped, `signature_block` and `signatures` dropped, an absent or null optional string omitted, an empty list omitted); write the kept fields as one compact JSON object with keys in ascending byte order and no trailing LF; hash it with SHA-256; **sign the 32 raw digest bytes**. The contract lists the seventeen keys in order and holds two worked preimages (the first is a fixture manifest whose signature was checked against it); the fixture carries a vector set. Every way a manifest can fail gives one class for its range, `expiry_unrecorded`.
- **Serves:** E36-REQ-08, -22, -26, -61, -62, -68 to -70, -91, -100 to -104.

### C-4 — The bundle, receipts and accounting (AD-28, AD-34)

- **Files.** `evidence.json` (index) and `evidence.json.sig` are **envelope files**: required, not listed in the inventory. The index's `files` inventory lists every **other** member exactly once with sha256 and bytes; a member not in the inventory is `format`; the signature covers `maos.evidence-index.v1\n` and the sha256 of the index bytes (55 bytes: the prefix line and the 32 raw digest bytes; `evidence.json.sig` is one JSON line with `key_id` and `signature`). The other members: `checkpoint.note`, `rows.jsonl`, `receipts.jsonl`, `unreceipted.jsonl` (unsigned hint), `manifests/` (retained and expired segments), optional `earlier.note`, `consistency.json` (informational), `audit-bundle.v1.json`.
- **Records.** `row` in one of the two shapes of C-1: a salt record (typed JSON values for the six clear columns and the five committed ones, `payload`, `leaf`, `salt`) or a `pc` record (the six clear columns, `payload` holding the replacement body, `leaf`, `pc`); `gap`; `range`. `leaf`, `pc`, roots and digests are 64 lowercase hex characters and `salt` 32; `payload` is base64 for a BLOB.
- **Receipts** (frozen texts in the contract; `receipts.jsonl` holds one JSON line per receipt: `type`, `body` with the exact message text whose UTF-8 bytes are the signed bytes, `key_id`, `signature` as 128 hex characters): `scrub` (adds `prev_replacement_sha256`), `expiry`, `backfill`, **`resume`** (`maos.receipt.resume.v1`: `log_id`, `resumed_size`, `resumed_root`, `abandoned_size` and `abandoned_root` or `unknown`, `signed_at_size`). A resume receipt is valid with one signature from a pinned receipt-use key; its checked position is `signed_at_size`; the verifier prints it and, because continuity was interrupted, **exits 3** where it would have exited 0. **`replacement_sha256` (v1.4.0)** is SHA-256 over the raw bytes of the replacement body as stored, with no tag and no length; it covers everything a `pc` record shows in place of the original, because such a record shows no committed column, and a `replaced` row's five columns are covered by its own leaf. **Canonical digests:** `nodes_sha256 = SHA-256( for each node in leaf order: u64be(size) || 32-byte hash )`; `gaps_sha256 = SHA-256( for each reason-1 gap in leaf order: u64be(leaf_index) || u64be(after_id) || u64be(last_id) || u8(reason) || 32-byte evidence )`. The empty list hashes to `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`; further vectors come with the 36.0 fixture.
- **Backfill receipt rules.** **Exactly one** is required; absent or duplicated is `evidence_required_missing`. Every reason-1 gap's leaf index must be below `leaf_count_at_backfill`. A reason-2 gap is `gap_unexplained` always.
- **Range rules and the others** as v1.1.0 (receipt plus manifest, whole-segment ranges, canonical maximal decomposition).
- **Exit statuses (frozen).** `0` full coverage: every position accounted, no failure, **`leaf_count_at_backfill` is 0** (a Host whose tree began with its log) **and no resume receipt is present**. **`3` pass with attestation only for the history below the backfill boundary**: every other rule satisfied, **whenever `leaf_count_at_backfill` is above 0**, with or without reason-1 gaps, because every row below the boundary is held as at backfill. `1` a failure class. `2` could not run, read or limit. **Zero verified or scrubbed rows with a positive head size is `no_verified_rows`** (non-pass, exit 1). Expired ranges backed by a receipt and manifest do not change the exit.
- **Export procedure.** Refuse while an erasure is open (OD-12). Catch up to a target; force a checkpoint; stream rows from one snapshot; recompute the root and compare; write `.partial`; sign the index and the file digests in private; then take the **publication lock** (AD-35) in shared mode, re-check eligibility (no erasure intent open, no `tlog_op` pending, `mutation_epoch` and `registry_generation` unchanged), and `rename`; release. A failed re-check discards the bundle and retries once, then refuses `evidence_export_raced_erasure`.
- **Ids run on, and a breach has a class (v1.4.1).** The predecessor starts at 0. A row's `id`, a gap's `after_id + 1` and a range's `first_id` must each be the predecessor plus one; the record's last id then becomes the predecessor, for a gap and a range as for a row. Ids that are missing with no record to explain them are `gap_unexplained`; a repeated or descending id is `format`. The record fails: a row counts as `failed`, the positions of a gap or range as `unaccounted`. Until v1.4.0 the rule had no class, so a verifier could ignore it and still match every fixture case.
- **A receipt binds a log, a row id and a frame id (v1.4.1).** Every receipt in the file is authenticated, used or not: shape, `log_id`, signature under a receipt-use key, key bound. One that fails counts for nothing and adds its class; so a backfill receipt past its key bound leaves no backfill receipt (`key_retired` and `evidence_required_missing`). A scrub receipt belongs to the one record that has **both** its `insertion_id` and its `frame_id`. A receipt that joins no record authorises nothing and raises nothing.
- **Byte forms (v1.4.0).** The contract fixes what a fixture author would otherwise guess (`encodings`, `evidence_bundle.index_fields` and `index_signature`, `receipts.json`, `verifier.json_verdict`, `verifier.class_exit`, `verifier.consistency.file`): one canonical JSON line form with keys in contract order; typed JSON values; the hex and base64 forms; the index fields, with a new `head_signed_at_ns` for the signing time E36-REQ-28 prints; the member check (a member whose digest differs from the signed index is class `signature`); the receipt body grammar and file order; the aligned decomposition of a range; the consistency proof file; the class-to-exit map (`format` exits 1; JSON the strict loader refuses is `input_unreadable` and exits 2); and the five verdict keys an expected file compares. For a row with a `tlog_shred` entry the exporter ships the `pc` record and never reads the five committed columns. The export warning names the five columns of unscrubbed rows.
- **Serves:** E36-REQ-15 to -19, -23, -24, -27, -35, -38, -72 to -75, -83, -84, -105.

### C-5 — The standalone verifier (AD-29)

As v1.1.0 (stdlib-only Python, classes, payload states, consistency rules, always-printed limits, Ed25519 rules, independence gate, clean room, fixture) with these changes:
- **Classes added:** `no_verified_rows`, `evidence_required_missing` (also for the backfill receipt), `limit`. **Payload state `held_at_backfill`.** The printed backfill line is **mandatory** (exactly one receipt); absent is `evidence_required_missing`.
- **Numeric limits (defaults, flag-overridable, printed at start):** tar members 4,096; per-member bytes 64 GiB in the directory form and **8 GiB - 1 in a tar or tar.gz** (a ustar size field has 11 octal digits; v1.5.1); total uncompressed bytes 128 GiB (above the 10 GB, 17-million-row case of C-2, whose `rows.jsonl` is likely above 8 GiB and so ships as a directory); line length 16 MiB; JSON depth 16; integer digits 20 (`i64` is 19 digits plus sign); receipts per file 10,000,000. Fixtures `line_too_long` and `oversize_total` use these values.
- **REAL values:** accepted only as `{"real_bits"}`; a bare JSON float stays refused.
- **Record shapes and verdict JSON (v1.4.0):** the two row shapes of C-1 with the class precedence of the contract; `--json` prints `exit`, `classes`, `head_size`, `counts`, `payload_states` and `resumed` under `maos.evidence-verdict.v1`, and an expected file compares those keys.
- **One order of checks (v1.4.1, contract `verifier.procedure`).** Stage a, inputs: the first failure ends the run with exit 2 and that one class (a refused trust file, tar or gzip is `input_unreadable`; a limit, nesting depth included, is `input_limit`). Stage b, the gate: envelope files, index shape, origin, index signature, the inventory (shape before digests; a member whose bytes differ from the signed inventory is `signature` whatever it holds), the note's grammar and origin, the head's signature policy. The first failure ends the run with exit 1 and that one class. Stage c, accounting under an authenticated head: every class raised is reported.
- **No count without a head and a root (v1.4.1).** `counts` and `payload_states` are null when the gate failed, and when the root could not be recomputed or differs (a missing position, an unusable leaf, a range that is not canonical, `root_mismatch`): no shipped leaf is then shown to lie under the signed head. `resumed` lists authenticated resume receipts only. The text report prints no verified figure and no share in those cases; what it recomputed locally it marks as not authenticated. The alternative, local counts with a marker, was rejected: one stop is simpler to build twice than a rule for each kind of failed head, and a reader cannot overlook a null.
- **Frozen spellings (v1.4.1):** `--trust`, `--json`, `--consistent-with` and the seven limit flags (`--max-tar-members`, `--max-member-bytes`, `--max-total-bytes`, `--max-line-bytes`, `--max-json-depth`, `--max-integer-digits`, `--max-receipts`), because the fixture's args use them. The accepted tar form and the allow-list of member names are in the contract.
- **Corrections from the first build (v1.4.2).** (a) **Independence gate.** The verifier must hold strings this contract gives it, so the gate allows schema ids and domain tags of the form `maos.<name>`, the origin prefix `maos/tlog/v1/` and the two schema ids of the fixture's vector files, and refuses every other string that names a producer path (`generate.py`, `crates`, `xtask`, `.rs`, `maos` followed by `-`, `_`, `/` or a backslash). It checks **shared source, not shared imports**: no run of identical code lines and no function with the same syntax tree as one of the generator's; a published algorithm written out the same way in both is a finding and the verifier's author writes it another way. The fixture runner is `tests/run_fixture.py`, so the allowed files stay `verify.py`, `README.md` and `tests`; the import allow-list binds `verify.py` alone. (b) **One gzip member.** The allow-list keeps neither `gzip` nor `zlib`; the verifier reads through `tarfile` and requires zero bytes after the tar's end and a decompressed length that equals the ISIZE trailer modulo 2^32. A further member that adds nothing, or only zero bytes of a congruent length, is not told apart; every accepted file still decompresses to the one tar the index authenticates, so no verdict depends on it. (c) **Clean room:** Python 3.9 (the floor) and 3.12, each by digest, with byte-identical result files; **one container per case**, which sees `verify.py` and that case's inputs only, while the runner and the expected answers stay outside. (d) **An eighth limit**, `document_bytes` (64 MiB, `--max-document-bytes`), for a file the verifier reads whole; a fixed cap would break E36-REQ-158. (e) `head_size` stays the authenticated head size on an exit 2 raised after the gate; the additive verdict keys (origin, signing time, signing keys, witness and freshness statements, boundary, consistency status, shares, the rows summary, the excluded ranges with `keep_days` and `now_ns`, limits, message) are never compared and may state nothing the frozen keys withhold. (f) **Row report (E36-REQ-23).** Once the root gate passed, the default report accounts for every row: verified rows as runs of consecutive leaf indexes (first and last index and id, state), every other row on its own line; `--rows FILE` writes one JSON line per row, and the file appears only when the root gate passed. Neither on exit 2 nor under a failed head or root.
- **Corrections before the freeze (v1.5.1).** (a) **Archives.** A tar or tar.gz member holds at most 8 GiB - 1 (ustar, 11 octal digits). The export refuses (`evidence_export_archive_member_too_large`, nothing published) and points to the directory form; the verifier refuses any other size form as `input_unreadable`. (b) **JSON lines.** The canonical form binds the producer; the verifier reads any valid JSON white space, escape and key order, because the signed digest covers the shipped bytes and every check runs on values; a line not closed by LF, a blank line, a duplicate key and a float stay `input_unreadable`. (c) **Index.** The witness list must equal the notes in `files` in order and `created_at` must be a real date and time: `format`, at b2. (d) **Backfill digest.** `gaps_sha256` is compared with the recomputed digest also when no gap is shipped: `gap_unexplained`. (e) **Ranges.** A range is accepted if any matching authenticated expiry receipt passes the manifest checks; file order never matters. (f) **Manifest signatures.** An entry counts only when its `algorithm` equals the pinned key's name exactly, else it is an invalid entry (the list is not refused); `signatures: null` or any non-list value is no valid signature and never falls back to the block; a bare float is refused anywhere, also under a dropped key (E36-REQ-170 wins over dropping unknown keys). **Known differences from the Rust command:** `verify-segments` refuses a foreign algorithm outright (E36-REQ-62) and may accept a float under an unknown key. (g) **One form per payload.** A BLOB payload written as `{hex}` is `format`. (h) **A reason-2 gap beside the id rule** raises both classes; the id rule is independent. (i) **Resume.** A resume receipt with `resumed_size` above the head, or equal to it with another root, is `format` and is not listed. (j) **Receipt numbers** have at most 20 digits; more is `input_limit`. (k) **Key bound.** See C-3: three receipt kinds declare `signed_at_size` themselves. (l) **E36-REQ-102 and -103** hold once the head is authenticated: a run that ends before that prints no principal and no boundary, and says so.
- **Reading the verifier's data model.** Manifest signed bytes follow the struct rule (fixture holds a manifest with an unknown field).
- **Serves:** E36-REQ-20 to -33, -64, -65, -68 to -75, -89, -106 to -114.

### C-6 — Retention, expiry and the disk bound (AD-30)

- **Floor** 184 days (PRD OD-2 recommended; 180 if option A); unset keeps everything; below floor refused at boot (OD-4).
- **Expiry state machine** (`tlog_expired.state`), pending operations run before ordinary candidates:
  1. **Eligibility.** Whole segment, newest row older than `keep_days`, `backfill_done`, a signed checkpoint covering it, key present, durability check (C-2), no continuity break.
  2. **`prepared` (verify before anything is deleted).** (a) **Archive the segment's manifest** to `segments/expired/<seq:010>.manifest.json` (copy, fsync, directory fsync) and verify its digest equals the registry digest and its signature verifies; (b) recompute **every leaf of the range**, ragged edges included, from rows and salts and build the root of the **covering signed head** from those leaves, the stored `tlog_node` values and the edges and tiles stored by earlier expiries; **it must equal the signed root**. A mismatch aborts `retention_nodes_mismatch` with the segment kept and the archived copy removed.
  3. **Stored proof material.** The range's canonical maximal aligned nodes, plus, for **each retained checkpoint size `m` inside the range, the canonical maximal aligned tiles of `[range start, m)` and `[m, range end)`** (no cap: at most `2·log2(range)` per size; for size 3 in an aligned block of 1,024 that is the tiles `[0,2) [2] [3] [4,8) [8,16) … [512,1024)`).
  4. **`receipted` is the one durable authorisation to delete.** One `BEGIN IMMEDIATE` transaction that, **inside it**, re-reads legal holds and open erasures (hold acquisition is itself a write transaction on the same database, so the two serialise); if none names the segment it signs the expiry receipt, stores the nodes and tiles, sets the state and appends the `audit.segment.expired` journal row (a failed write fails the step). **A hold before this transaction stops the operation; a hold after it does not**: recovery always finishes bookkeeping, because the files may already be gone and refusing `done` could not restore them.
  5. **`unlinking`.** A missing or mismatched archive prevents **either** source unlink (the segment file and the original manifest). The file is removed (NotFound tolerated); the original manifest is removed only when the archived copy exists and its digest matches the receipt; on retry a missing source is accepted only when the destination matches.
  6. **`done`.** One transaction: mark the registry row expired; **`DELETE FROM transparency_log_sealed_ids WHERE segment_seq = ?`** (as `rotation.rs:1103-1116`); delete the range's salts, shred rows and scrub receipts.
- **Age and span, blockers, status states, conditional disk bound** as v1.1.0 (observed span; rotation blockers; `degraded_*`; `bounded` only without a blocker).
- **Serves:** E36-REQ-36 to -43, -59, -60, -76, -79, -80, -126 to -128.

### C-7 — Verification on replay (AD-32)

As v1.1.0. Replay and the verifier are different commands with their own exit tables: replay keeps 3 (legacy refused), 4 (tail refused), 5 and 6 (accepted); the verifier's exit 3 means a pass resting on the backfill attestation. Erased and replaced rows are `payload_unverifiable`. **A `held_at_backfill` row binds the replay entry's payload to the bytes held at backfill, labelled as such** (the entry is replayable, and the output says those bytes are as held at backfill, which may be a pre-upgrade redaction and not the original); `original` rows bind as before. **Erased and replaced rows (v1.4.0):** `timestamp_ns`, `spirit_pid` and `boot_nonce` are still compared; `intent`, which the commitment vouches for on `original` and `held_at_backfill` rows, is not compared (an erased record carries none; a replaced record carries what the scrub left), and the output of `payload_unverifiable` names the intent with the payload.

### C-8 — Control rows (AD-31)

`checkpoint_coverage` and `audit_retention`, both `closed`. Fault-injection lists in the contract grow with C-10 and C-6.

### C-9 — Release evidence (AD-33)

As v1.1.0, with three corrections to how it is built (v1.4.2): the generator is `packaging/release-evidence.py`, which `cargo xtask release-dry-run --evidence` and the release workflow run; there are two signed sums files, `SHA256SUMS` for the binaries and `SHA256SUMS-packages` for packages, scripts and recipes, each listing the companions of its own subjects; `packaging/verify-release.py` needs the `cryptography` package for the Ed25519 check and nothing else, as it did before this epic. Only the evidence verifier of C-5 is standard library only. A script's SBOM has no bundled component and states the script's own Python floor and runtime requirements.

### C-10 — Mutation protocol, erasure hardening and publication (AD-35)

- **One connection opener.** `maos_iac::adapter::transparency_log::open_log_connection(path, role)` is the only function that constructs a `rusqlite::Connection` to the log, a segment or a staged copy. It sets `secure_delete=ON`, the busy timeout, WAL for the live file and, when the store is activated, registers `maos_tlog_writer()`. `cargo xtask check-log-openers` scans the crates that touch these files (`maos-iac`, `maos-audit`, `maos-cli`, `maos-bin`) and fails on any `Connection::open*` of a log or segment path outside an allow-list (`xtask/log-openers.toml`: file, function), the pattern of E35's `check-outbound-sites`.
- **Sealed scrub protocol** (durable from the first transaction):
  1. **Refuse up front without the sealer or key** (the pre-change behaviour, `rotation.rs:1399`), before any state change.
  2. **First transaction:** shred, receipts, epoch bump **and** a `tlog_op` row `(op_id, kind=reseal, seq, id range, phase=shredded, the forget intent id, the exact replacement bodies per frame id (the redacted bodies that will be live), the staged file names)`. Recovery **verifies each stored replacement's SHA-256 against the receipt's `replacement_sha256` before advancing**, and a kind 28 or 29 replacement is reproduced from these inputs, not recomputed from the principal.
  3. Stage the replacement: copy, `UPDATE` with `secure_delete` on, **`VACUUM INTO` a new file**, fsync, check the rowid-to-frame-id mapping and row count against the old file, remove the intermediates; record `phase=staged` with the new file digest. **The staged names were recorded in step 2**; if a staged artifact is missing at recovery it is recreated from the old file (still present until the renames) and the stored replacements.
  4. Sign the manifest, stage it, record `phase=manifest_staged` with its digest.
  5. Rename file, rename manifest; then in one transaction update the registry, bump `registry_generation` and **delete the `tlog_op` row**.
  Boot recovery reads `tlog_op` and resumes from its phase (`shredded`: restage; `staged`: restage manifest; `manifest_staged` or later: redo the renames idempotently by digest). Tests: kill before and after each phase and between the two renames.
- **Admission rows and retract after a scrub (v1.6.1).** The reader audit of 36.2-B found that the forget's admission owner map selects kind 7 rows by `intent = 'lifecycle.load'`; a scrubbed load row (intent `frame.scrubbed`) was no longer met, a distillate written by that pid had no owner, and the forget refused to complete, where a tombstone body used to answer "owned by nobody". Ruling: a load row is a legitimate target (a forget of a Spirit principal named in its body), so it is not excluded; the full-body statement **keeps `intent` on a kind 7 row whose intent is `lifecycle.load`** and rewrites it on every other row. The literal is a closed kernel string with no personal data; the verifier never shows the five columns of a pc record, and recomputes the leaf of a salt record from the values shown, so no frozen byte or case changes. Rejected: excluding load rows from the sweep (a forget of a Spirit principal would leave its name in them); a second owner lookup keyed on `frame.scrubbed` (it would also match a scrubbed non-load kind 7 row and could mask the real owner of a pid, leaving a distillate unscrubbed); keeping `intent` on every row (the erasure claim for the column would fail). Retract: a scrubbed frame has no author left and no content, so a guest `Retract` of it is refused with `retract_authority_violation`; the claim row states that a scrubbed frame cannot be retracted.
- **What a scrub rewrites (v1.4.0).** Nothing ever rewrites the seven clear leaf fields. A **full-body scrub** (every kind except 28 and 29; the body becomes the kernel tombstone) sets, **in the same `UPDATE` as the payload**, `from_spirit_id = ''`, `to_spirit_id = ''`, `capability_token = NULL`, `correlation_id = NULL` and `intent = 'frame.scrubbed'` (v1.6.1: except on a kind 7 `lifecycle.load` row that had no capability token, which keeps its intent). A **dimensional scrub** (kinds 28 and 29), which keeps the record and removes one principal's values from its body, **leaves the five columns as they are** so that the record stays usable by its readers: a stated limit. The sealed reseal applies the same rule in its staged `UPDATE`; `tlog_op` still stores bodies only, because the columns follow from the kind. The rule holds from 36.2-B whether the tree store is dormant or active: it is a forget effect on the row, not evidence maintenance. The commitment kept in `tlog_shred` is computed before the rewrite, so no leaf changes. This is Host behaviour, not frozen bytes: a `pc` record shows none of these columns, so a later change of the rule needs no new format.
- **Rows that are never scrub targets, and lookups after a scrub (v1.4.0).** The sweep excludes rows whose intent is `principal.forget`, `principal.forget.held`, `principal.forget.intent` or `distillate.redacted`, or begins `principal.uninstall.`, at discovery, at certification and on the sealed path; 36.2-B pins that with a test. So the forget-intent and forget-done indexes and the rotation blockers for an open forget intent and a completed-forget marker never meet a rewritten row. The outstanding-redistill blocker reads request rows that hold frame ids and a pid only (`crates/maos-domain/src/memory.rs:450-456`). Participant recall selects by `spirit_pid` and the recipient and consent side tables (`transparency_log.rs:403-405`), none of them rewritten. The forget replay lookup finds the completion row by `correlation_id`; a forget selects that row only when another principal's id occurs in its body, and then the lookup finds nothing and the forget runs again (idempotent), where today it finds a tombstone and fails (`operator_door.rs:3081-3082`). Every other row a full-body scrub touches is no longer found by intent, correlation, endpoint or token, and is still found by frame id, insertion id, kind, pid, boot and time. The task and ask readers already treat a tombstone body as no record (`crates/maos-bin/src/directed_task.rs:1409-1425`, `:1506-1560`). **36.2-B audits the other readers** listed in the contract (`leaf_and_tree.scrub.lookups_after_scrub.audit_in_36_2_B`), one test each; a reader that needs a column stops the story for a design revision.
- **Pending scope.** A pending `tlog_op` excludes the windows overlapping its id range and, because a head covers a contiguous prefix, the heads beyond it (C-2). If recovery cannot finish (key removed after `shredded`, damaged staging), status shows `degraded_erasure_recovery`, export refuses, windows before the stall continue.
- **Lock order (one, stated).** (1) the **erasure flock** `tlog.erasure.lock`; (2) the rotation `gate()`; (3) `erasure_holds`; (4) the adapter mutex `inner`; (5) the SQLite write transaction. A scrub, live or sealed, takes (1) **first and blocks for it before holding anything else**. The **cycle flock** `tlog.cycle.lock` is independent: its holder takes (2) to (5) only, never (1), and a scrub never waits for it; a forced checkpoint after a scrub runs after the scrub released (1). **An exporter takes the shared (1) only after releasing every adapter lock**: its final eligibility check reads through a read-only connection, never through `inner`, so it cannot hold something a scrub needs while waiting for it. **Boot recovery takes (1) exclusively before it touches a `tlog_op`.** No code waits for a flock while holding (2) to (5).
- **Private artifacts.** The exporter writes `<out>.partial` with mode 0600 and removes it on every error path; every export, every Host start and every completed scrub also removes stale `*.partial` files of dead exporters (a read verb such as `audit status` removes nothing), because releasing a flock does not delete a file that holds payloads and salts.
- **WAL truncate, bounded.** Scrub completion requests `wal_checkpoint(TRUNCATE)` and retries for up to 30 seconds (`audit_scrub_truncate_wait_secs`, default 30). Readers the Host controls (the cycle, the export snapshot) release their read snapshots between windows. If a foreign reader still blocks it, the erasure **completes** (it does not stay open) with status `scrub_wal_pending`, and the truncate is retried every policy tick; the claim wording below covers the interval.
- **Publication lock.** `<audit dir>/tlog.erasure.lock`, an advisory `flock`. A scrub (live: around its transaction; sealed: from the first transaction to the final one) takes it **exclusively**; export takes it **shared** only for the final eligibility check and the rename. A scrub that starts after the export's check waits for the rename; an export whose check comes after a scrub started waits for the scrub to finish and then re-checks, which fails the epoch comparison and discards the bundle. The in-process forget fence is kept as an early look only. This works across processes because the lock is a file lock; the epoch comparison is read under it.
- **Erasure claim, scoped.** After a scrub, the payload, the salt and, after a full-body scrub, the original values of the five committed columns are not recoverable through SQLite, the evidence bundle or the Host's files **for data deleted after the upgrade** (from 36.2-B). They are not claimed unrecoverable for: data deleted **before** the upgrade (earlier rotations and resealed segments left payloads in free pages and freeblocks because `secure_delete` was never on; an overwrite pass is not built; a Host that needs one must rebuild the live file and its segments offline with `VACUUM INTO` into new files), raw media, filesystem snapshots, SSD wear levelling, backups, SIEM sinks, bundles exported before the scrub, or WAL frames until the truncate completes. The test passes on fixtures created after the upgrade; a pre-upgrade fixture is included as the documented negative case. After a full-body scrub the raw byte scan also looks for the five original column values.
- **Erasure limits, disclosed and not fixed here (v1.4.0).** (a) **The forget sweep selects a row by its body.** A principal id that occurs only in a header column does not trigger a scrub, and that row keeps the id in the database and in every bundle. (b) **The forget completion row** is not selected by its own forget (its body is written without the principal's text) and keeps a `correlation_id` that is an unsalted digest of the principal and the reason: whoever can guess both can confirm them, from the database and from any bundle. The ask and A2A-send replay keys are derived the same way and stay on unscrubbed rows. (c) A dimensional scrub leaves the five columns in the database; a bundle does not carry them for an erased row, but a row scrubbed this way before it was leafed is leafed with them and ships them. (d) **Side tables are outside the tree and outside this scrub**; moving columns into the commitment erases nothing in them. (e) The six clear columns of a scrubbed row stay. (f) A row scrubbed before 36.2-B keeps its five columns and ships them as held at backfill. (g) After an erasure nobody can verify the five columns, and what the database then holds in them is unauthenticated. Making the sweep match header columns, or keying the replay digest, is a redesign of forget and is not part of this epic.
- **Serves:** E36-REQ-34, -60, -92, -93, -118, -122 to -127.

### C-11 — Signer state, continuity and downgrade (AD-36)

- **Signer state file** `<audit dir>/tlog-signer.state` (mode 0600, beside the key material, **outside the log database**): `version`, `checksum` (SHA-256 of the canonical body), `log_id`, `last_size`, `last_root`, the frontier at `last_size`, and a `keys` list: for each key its public key, algorithm, use and the **size at which it stopped signing** (null while active). **No registry digest**: a registry changes legitimately with every rotation, reseal and expiry, and a digest recorded at publication would break continuity on a healthy Host that rotates and restarts before the next head.
- **The database keeps the same facts.** `tlog_state` stores `signed_size`, `signed_root` and `signed_frontier`, written **in the same transaction as the `tlog_checkpoint` row**. The signer file is written after that transaction (write temp, fsync, rename, fsync the directory). Rows leafed but not yet signed reuse their **stored salts**, never fresh ones, so the Host cannot fork its own history.
- **Start comparison, at the signed size** (the database may be ahead; that is normal):

| State found | Meaning |
|---|---|
| Database `signed_size` equals the signer's `last_size` and the roots are equal | Healthy; signing the same `(size, root)` again is an idempotent re-sign |
| Database ahead of the signer | Normal after a kill between the head's transaction and the signer write. The Host recomputes the frontier at the database's signed size from its leaves, requires it to extend the signer's frontier and to equal `signed_root`, and then advances the signer file. This includes the **first head**: a signer file in phase `bootstrap` with a database `signed_size` above 0 is promoted to `active` the same way |
| Signer file in phase `bootstrap` (`last_size` null) and the database has no `signed_size`, or `tlog_state` is absent or carries the same `log_id` | **An interrupted first activation**: no head was ever signed, so nothing is lost. The Host continues the activation with the recorded `log_id` (a half-built tree store is discarded and rebuilt); no continuity is claimed or broken |
| Signer file absent and the database has `tlog_state` with no `signed_size` | Activation interrupted before the marker was durable: the Host starts the activation again with the marker first |
| Signer ahead of the database, same size with a different root, signer file absent, torn (checksum or version wrong) or corrupt | **Break**: `checkpoint_continuity_broken`, no head is signed, status says which of the five |
| `tlog_state` absent while a signer state exists **in phase `active`** (a head was signed) | Break, never a re-backfill: this is loss of an established signer state |

- **A restart during a backfill (v1.5.0).** The signer file stays in phase `bootstrap` until the first head, about 25 s after activation, so only that interval can be redone from scratch (the row "interrupted first activation" above). After the first head the signer is `active`, `tlog_state` exists with `backfill_done` 0 and a `backfill_target_id`, and the Host resumes the cycle at `leafed_through_id`. `tlog_state` absent with an `active` signer stays a break, as before; a backfill is never started twice.
- **First activation and the bootstrap marker.** Activation writes durably, **in this order**: (1) the signer file with `phase: bootstrap`, the new `log_id`, `last_size: null` and an empty key list (the marker); (2) `tlog_state` with the same `log_id` and no `signed_size`, then the backfill; (3) on the first head, the checkpoint transaction (database) and then the signer file with `phase: active`. A kill between any two writes leaves one of the rows of the table above. The marker is the only thing that tells an interrupted first activation (no head ever signed) from the loss of an established signer state, which stays a break; an A1 able to rewrite the signer file is A2 (the OS-principal precondition).

- **Segment files are a separate startup check.** Every registered, unexpired segment must exist with the recorded size; a missing or mismatched file sets the status `degraded_segment_files` (export refuses, expiry waits). A pending `tlog_op` is reconciled first (a half-finished reseal explains a staged file). This does **not** by itself end continuity: old-binary expiry that unlinked files then failed its registry update shows here, and a replaced row with files in place shows at the next export recompute (`evidence_store_diverged`).
- **Operator actions.** `maosctl audit resume --head <note>` re-establishes the signer state **only if the database reproduces the head the operator supplies**: the note's signature verifies with the Host's key and the database's tree at that size has the same root (recomputed from rows, salts and the stored expired nodes). It then writes the signer file from that head and **leaves a trace**: (a) a signed **`maos.receipt.resume.v1`** (frozen; `log_id`, resumed size and root, the last abandoned size and root if known else `unknown`, `signed_at_size` = the resumed size), stored in `tlog_receipt` and shipped in every later bundle's `receipts.jsonl`; (b) every `tlog_checkpoint` row **above the resumed size is moved to `tlog_checkpoint_abandoned`** (kept, marked, never advertised, never used for `--since`, which answers `evidence_since_unavailable` with the reason `abandoned`); (c) when the resumed size is **below the database's latest signed size**, the command refuses with `checkpoint_resume_would_abandon` unless the operator passes `--abandon-later-heads`; (d) it prints that auditors holding an abandoned head will see `inconsistent_head`. The verifier prints "continuity resumed at size S; heads above S abandoned (last abandoned size X, root R)" and exits 3, as for a backfilled log. `maosctl audit new-origin` is the **last resort**: it retires the old signer state (kept, marked), mints a new `log_id`, runs a backfill with a new backfill receipt and prints that continuity with every earlier head has ended.
- **Key rotation.** The operator replaces the seed file and restarts. The Host derives the evidence public key; if it differs from the active key in the signer state it records the old key's **stopped-at size** (the last size that key signed), appends the new key and signs the next head with it. `maosctl audit trust-file` emits every key from this list with `valid_through_size` for retired ones. The base key (manifests, bundles, trajectories) rotates with the same seed; manifest keys carry `retired` but no size bound, since a manifest has no tree position.
- **Downgrade: detected where it can be.** The trigger guard (C-10's opener registers `maos_tlog_writer()`; triggers abort `UPDATE` and `DELETE` of `transparency_log`, `DELETE` and `UPDATE OF expired_at_ns` of `transparency_log_segments`) is a guard, not a barrier: on SQLite 3.46 a connection without the function can append and read, its `UPDATE` and `DELETE` fail, but `INSERT OR REPLACE` on an existing id succeeds, and old expiry unlinks files before its guarded statement runs (`rotation.rs:1083-1111`). **A mutation under an old binary is unsupported.** What is lost: continuity of the origin where the signer comparison breaks, consistency with every earlier head, and scrub and expiry evidence for the period. The documented detection point differs per case:

| Case | Where it is detected |
|---|---|
| Append-only downgrade | Not an event; re-upgrade leafs the new rows |
| An old mutation rejected by the guard, files unchanged | Not an event (assert file digests unchanged) |
| A covered row replaced (`INSERT OR REPLACE`) | Next export recompute: `evidence_store_diverged` |
| Old expiry unlinked files, registry update failed | Startup `degraded_segment_files` |
| Legitimate rotation, then a crash | Nothing: no digest to disagree, continuity unbroken |

- **Backup and restore.** A restore of the database alone leaves the signer ahead: a break. **Restoring the database and the signer state together, or reverting a snapshot of both, is a silent fork** under the same origin: only an auditor holding a later head sees `inconsistent_head`, and detecting it is E37's truncated-tail work. Backup order: **signer state first, then the database** (a restore then finds the database ahead, which is normal); the signer state is in the backup set of `maos-audit`'s backup module. The separation of A1 from the signer state needs the **database writer and the signer-file owner to be different OS principals**; for a same-user writer, A1 is A2. A1 here means another local user, restore tooling or a file-editing mistake.
- **Status.** `degraded_continuity` (a break) and `degraded_segment_files` join the retention states; expiry waits on a covering signed head, so a break stops it.

- **Serves:** E36-REQ-117 to -121 and the new continuity clauses.

### C-12 — Activation order and epic exit (AD-36)

- **Dormant until the hooks exist.** 36.2-A adds the crate, the table definitions, the cycle code, the signer trait and the opener **without wiring any of it into the Host**: `tlog_state` is never created, no task runs, no head is signed, the triggers are not installed. 36.2-B installs the mutation hooks (scrub receipts, sealed protocol, expiry state machine, opener gate), each behaving exactly as before while the store is dormant, and maintaining it when active. One exception (v1.4.0): the column rewrite of a full-body scrub (C-10) applies from 36.2-B on, dormant or active. **36.2-D activates**: creates `tlog_state` and the signer state, backfills, starts the cycle, installs the triggers and registers the function, in one step. Every story leaves a verifiable log: before 36.2-D no head exists and nothing is claimed; after it, every mutation maintains the evidence.
- **Rulings on the refined stories (v1.6.0, contract `story_rulings_v1_6_0`).** (1) The one connection opener is defined in `maos-tlog` (feature `store`) and re-exported by `maos-iac` at the contract path: twelve of the 34 log sites are in `maos-audit`, which must not depend on the adapter. The gate scans nine crates and knows the statuses `opener`, `legacy`, `not_log`. (2) `tlog_op` is the one table a dormant Host may hold, created by the first sealed scrub; dormant still means no `tlog_state`, signer file, task or triggers; activation initialises `store_bytes` from the real tables. (3) A sealed scrub checks its key before any request, copy or row; the redistill requests go in the protocol's first transaction and the markers in its last, so a kill leaves neither half. (4) Seven sites are `not_log`; OD-14 is A when the search finds no reader of the marker's value (the classifier pins the field name only and accepts both shapes); `tlog_op.replacements` holds record content and the contract wins over the 36.2-A schema comment. (5) A Host with no `tlog_state` expires as today plus the `synchronous` check, archives nothing and signs nothing; the tree clauses of REQ-39 are tested on a test-kit store and the two-generation export is a 36.3 journey step. (6) 36.2-B2 lands `audit_retention`, 36.2-D `checkpoint_coverage`. (7) No `maosctl audit status` before 36.5: earlier stories return typed values. (8) 36.2-D builds the store-side answer to a request from an earlier size (`abandoned`, `pruned`, `unknown`) and the checkpoint pruning job; 36.4 wires `--since`. (9) 36.3 writes the whole claim row; 36.5 checks it. (10) 36.3 builds the journey with its own steps, 36.4 adds one, 36.5 runs it all. (11) The floor is 184 (decided). (12) `audit replay` takes `--trust`, prints its labels on stderr, leaves the trace shape alone and gets a dated `BREAKING.md` entry for the v1 exit 3. (13) OD-4's "named first" means named before the boot refuses; the ADR-072 amendment and the hosted run are the operator's. (14) Activation runs in `maos serve` only. **Journey in CI:** the existing `journey-hermetic-tier-1` job runs it inside its 20 minutes with a log of a few thousand rows; it writes its bundle to `MAOS_JOURNEY_EVIDENCE_OUT` and the `evidence-clean-room` job verifies the uploaded artifact in its per-case containers. **hello-spirit:** the journey needs log rows, not a completed directed task; the replay session of `cassettes/j0/shell-intro.json` writes them. **Export during a pending sealed operation:** `evidence_export_erasure_open`.
- **Journey** `crates/maos-journey-test/tests/evidence_core_36.rs` (steps in the contract).
- **Claim row** (`RELEASE-HOLDS.md`, 36.3; includes `resume` (an operator may rewind to a reproducible head and abandon later ones; the resume receipt and the verifier output show it), the paired-restore silent fork, backup order signer state first then database, the separate-OS-principal precondition for A1, the retired-key limit, and that the verifier exits 3 whenever history was backfilled): the threat table; a head attests what the store held when signed; the unsigned window; side tables outside; erased payloads are not verifiable and replaced rows verify only the replacement; pre-tree history attested as held at backfill (verifier exit 3); rows appended during a backfill are covered only after it ends, hours for a very large log (v1.5.0); a scrubbed frame can no longer be retracted (v1.6.1); a retired key can forge a pc scrub or expiry receipt below its bound and a backfill, resume or pc-none scrub receipt of any content, since those declare `signed_at_size` themselves (v1.5.1); a receipt attests the act, not its authorisation; downgrade mutation unsupported and what it loses; shard logs, `approval_decision_log` and the Postgres target not checkpointed; the container image has no offline evidence; the erasure claim limits of C-10. **v1.4.0:** the row states, in the operator's words, each erasure limit of C-10 (a principal id only in a header column is not scrubbed; the forget completion row keeps a guessable digest of the principal and the reason; a dimensional scrub keeps the header; side tables; the clear columns stay; rows scrubbed before the upgrade) and that the five committed columns of an erased row cannot be verified.

## Data schema and migrations

As v1.1.0 with: eleven `tlog_*` tables (`tlog_unreceipted`, `tlog_op`, `tlog_checkpoint_abandoned` added); the signer state file; `segments/expired/`; `tlog.cycle.lock` and `tlog.erasure.lock`; one host key more, `audit_scrub_truncate_wait_secs` (absent `default(30)`); the opener allow-list `xtask/log-openers.toml`. v1.4.0 adds no schema: a full-body scrub writes the constants of C-10 into five existing columns. **Upgrade notes:** the first start after 36.2-D backfills; a downgrade is for appending and reading only, mutation under it is unsupported and ends continuity.

## Component and state flows

```mermaid
sequenceDiagram
  participant App as Append path (unchanged)
  participant Cy as Cycle (flock owner)
  participant Ss as Signer state file
  participant TS as tlog_* tables
  App->>TS: INSERT row
  Cy->>Cy: capture target id
  loop windows up to the target
    Cy->>Cy: read raw rows, compute
    Cy->>TS: one txn: epoch, generation, overlapping ops unchanged? then salts, nodes, state
  end
  Cy->>Ss: frontier extends last_root? write new state atomically
  Cy->>TS: insert checkpoint (size = leaf count)
```

```mermaid
stateDiagram-v2
  [*] --> prepared: archive manifest, verify whole range against a signed root
  prepared --> receipted: receipt, nodes, tiles, journal row (one txn)
  receipted --> unlinking: durable receipt; archive digest matches
  unlinking --> done: registry, sealed ids, salts (one txn)
  prepared --> [*]: mismatch, nothing deleted
```

**Crash and failure table** (each row is an acceptance test of the story shown).

| Case | Story | Assertion |
|---|---|---|
| Kill between row commit and cycle | D | Tail |
| Kill inside a window txn, after window, inside checkpoint insert, disk full | D | As v1.1.0 |
| Saturating append load; cycle at its captured target | D | Head signed within two intervals; size equals leaf count |
| Scrub between read and commit, row unleafed or leafed | B+D | No salt for a scrubbed row; receipt `pc = none` or `pc` |
| Sealed scrub with no key | B | Refused before any change |
| Kill at each sealed phase and between renames | B | Recovery completes; file, manifest, registry agree |
| Pending sealed op | B+D | Only overlapping windows wait; status `degraded_erasure_recovery` if stuck |
| Kill at each expiry state; missing source manifest at `unlinking` | B2 | One journal row; archived manifest matches before either unlink |
| Damaged salt or ragged edge before expiry | B2 | `retention_nodes_mismatch`, segment kept before either unlink |
| Hold acquired before / after the authorising transaction | B2 | Before: stops; after: recovery finishes |
| Two-generation expiry; `--since` size inside an expired block (size 3 in 1,024) | B2+36.4 | Export verifies; proof from stored tiles |
| Export raced by a scrub | 36.3 | Waits on the lock or discarded; no pre-scrub payload published |
| Downgrade outcomes, five distinct cases (append-only; rejected mutation with unchanged files; replaced covered row; old expiry with missing files; legitimate rotation then a crash) | D+36.3 | Each detected at its documented point (C-11 table); a failed old CLI exit is not evidence that files survived |
| Signer state matrix: database ahead, kill between signer write and checkpoint insert, signer absent or torn or ahead, restart after rotation, reseal and expiry, paired and unpaired restores in both copy orders | D | Per the C-11 comparison table; only the signer-ahead, absent, torn and mismatched cases break continuity |
| Tree store reset with the same `log_id` | D | Refused, no silent re-backfill |
| Keyless live scrub | B | `scrub_unreceipted`; keyless sealed scrub refused |
| Full-body scrub, live and sealed, of a row with a sentinel value in each of the five committed columns (v1.4.0) | B | The row holds the scrub constants; leaf and heads unchanged; the bundle's record is `pc`-only; the byte scan finds no sentinel |
| Dimensional scrub of a kind 28 or 29 row (v1.4.0) | B | Body replaced, five columns unchanged in the row, record `pc`-only in the bundle |
| A principal id only in a header column; a forget whose completion row carries the replay key (v1.4.0) | B | Documented negative cases: no scrub; the completion row keeps its key and the replay answers |
| Foreign WAL reader blocks truncate | B | Erasure completes, `scrub_wal_pending`, retried |
| Two offline commands | D | Second gets `checkpoint_cycle_busy` |
| Scrubbed million leafed rows | D | Rotation trigger unchanged |

**Code contention and lanes.** As v1.1.0 with 36.2-B and 36.2-D on `transparency_log.rs` and `rotation.rs` in that order: B edits hooks and the opener; D edits open (table creation, function registration, activation); 36.2-A touches neither.

## AI and probabilistic boundaries

None added.

## Invariants and decisions

### AD-25 — Typed row values and a salted commitment over the payload and five columns; leaves never change; the head size is the leaf count
- **Rule:** C-1. **Decided in v1.4.0 (architect, beyond the gate rule):** `intent` and `capability_token` move inside the commitment with the three id columns the gate named; `kind` stays clear. **Cost accepted:** the five committed columns of an erased row cannot be verified. **Rejected:** unsalted hashes; re-signing; the sorted-frame-id root; a salt column; fixed-width UTF-8 encoding; **omitting REAL** (the segment digest already has it); using the rowid as the size; **keeping `intent` clear beside a new closed class column** (one more column to freeze, and `kind` already is the closed class); **keeping `capability_token` clear** (a failed verification records presented bytes); **a second commitment for the columns** (two salts and two shred rows per row for no gain); **new version ids** (nothing was issued under the old layout).
- **Serves:** E36-REQ-10, -23, -29 to -31, -93.

### AD-26 — Frontier, node10 and salts in the log database; a targeted cycle under a database-scoped lock
- **Rule:** C-2. **Rejected:** a permanent leaf per row; a per-instance mutex as ownership; `store_bytes` that counts salts only; sizing a head by rowid. **v1.5.0:** backfill windows start at least 200 ms after the previous one ended; steady catch-up stays at 20 ms; no Host key; no idle shortcut. **Rejected in v1.5.0, with their cost:** (1) keep 20 ms: fails the spike (+24.1%, +41.0%, +20.0% against 10%); (2) a per-window salt key: gives up per-row shredding, which OD-9's scrub with a signed receipt relies on, and is no less unmeasured; (3) a gap that shrinks on an idle Host: a mutex-wait counter on the append path, detection lag exposed to the failing load, an unmeasured transition, one more paired measurement, to save hours on a step that blocks nothing urgent; (4) 100 ms or 50 ms: no measurement exists between 20 and 200 ms and a new paired session takes hours; (5) fewer rows per window at 20 ms: the cost per window is a mutex wait and an fsync-bound commit, so window count and not row count drives it (`[INFERENCE]`, unmeasured); (6) the gap as a Host key: invites unmeasured values; (7) a 200 ms gap start to start, exactly as measured: when the mutex wait exceeds 200 ms it falls back to back windows, the failing case.
- **Serves:** E36-REQ-03 to -07, -10 to -12, -38, -85, -86.

### AD-27 — Evidence subkey, name-free key ids, purposes and bounds, dual-written manifests
- **Rule:** C-3. **Rejected:** the base key for notes and receipts; a marker in the signed note; a list in v1 bundles; verifier defaults for the policy; an unbounded retired key for receipts.

### AD-28 — Raw rows, receipts, a signed index that excludes itself
- **Rule:** C-4. **Rejected:** SQLite files in the bundle; markers or manifest lists as evidence; the journal row as expiry evidence; one share figure; an index that lists its own digest.

### AD-29 — A stdlib-only Python verifier; numeric limits; Ed25519 rules agreed with the Rust loader
- **Rule:** C-5. **v1.4.1:** one order of checks; a verdict carries no row, count or resume under a head it did not authenticate, and no count under a root it did not reproduce. **Rejected in v1.4.1:** local counts with a marker; a class of its own for a refused trust file; counting an unauthenticated backfill receipt as the one receipt; listing a failed resume receipt in `resumed`; a failure class for a receipt that joins no record (it authorises nothing, and an expired range may lawfully leave one behind); per-cause classes for a manifest.

### AD-30 — Floor, a state machine that verifies against a signed root before it deletes, kept manifests, exact proof tiles
- **Rule:** C-6. **Rejected:** a ten-node cap (a size 3 inside a 1,024 block needs eleven nodes); comparing only level-10 nodes; deleting before the archive is verified; dropping the sealed-id delete.

### AD-31 — Both control rows `closed` — Rule C-8.

### AD-32 — Replay separates legacy, tail and missing evidence — Rule C-7.

### AD-33 — Release evidence per enumerated subject — Rule C-9.

### AD-34 — Every accepted absence carries evidence signed at the time of the act
- **Rule:** receipts (scrub with chain, expiry, backfill); a keyless live scrub proceeds with an unsigned hint and is a non-pass; a keyless sealed scrub is refused. **Limit:** a receipt attests the act, not its authorisation; A2 can sign anything.
- **Rejected:** deferred receipts; marker rows; a requirement of the key for every live scrub.

### AD-35 — Mutations are serialised, deletion is as physical as the claim, one opener
- **Rule:** C-10. **Rejected:** a global `sealed_pending`; a read-only downgrade by mode; an in-process fence as the publication barrier; an overwrite pass for pre-upgrade data (scoped out instead); an unbounded wait for the WAL truncate. **v1.4.0:** a full-body scrub also rewrites the five committed columns; a dimensional scrub does not; the forget sweep is not changed and its limits are disclosed. **Rejected in v1.4.0:** leaving the five columns in a fully scrubbed row (the erasure claim would be false for them); rewriting them on a dimensional scrub (the record must stay usable); making the sweep match header columns or keying the replay digest in this epic (a redesign of forget); binding the scrub constants into the receipt (a `pc` record shows no column, so there is nothing to bind).

### AD-36 — The signer remembers; downgrade is detected; activation comes last
- **Binds:** E36. **Prevents:** a head signed over a tree store reset by a no-key writer; a Host that silently continues after an unsupported mutation; a signing story that ships before the hooks that keep it true.
- **Rule:** C-11 and C-12.
- **Rejected:** preventing downgrade mutation (tested: not possible with a trigger); keeping the frontier only in the log database (an A1 can rewrite it); activating signing in the first story.
- **Serves:** E36-REQ-117 to -121 and the continuity clauses.

### Kernel forecast (AD-1)

Zero tokei lines in `maos-kernel-core` for every story; no kernel file is edited; the `maos_iac::*` re-export adds none. A story that finds otherwise brings itself to zero or below in the same story.

## Stack

As v1.1.0; adds `flock` through `libc` or `fs2`-style locking already used in the workspace [INFERENCE: 36.2-A confirms an existing lock helper, else a small one in `maos-persistence`].

## Spine impact and deferred

Proposed spine edits: AD-2 (key id, evidence subkey, dual-write); AD-10 (witness status derived and signed in the index, not in the note); contract index rows (evidence bundle, receipts, trust file, signer state, retention); AD-11 (two rows); ADR-072 amendment (floor, expiry order, receipts, kept manifests, secure delete, opener); ADRs from ADR-079. PRD wording: see the result of this pass.

## Story map

36.2 is five stories (A, B, B2, C, D). The reason for each dependency is in the right column.

| Story | Outcome | Content | After, and why |
|---|---|---|---|
| **36.0** | Baseline and golden fixture, by an author other than 36.1's | Baseline (committed-append counter, effective `synchronous`, `secure_delete`), fixture and generator, column-writer grep (done 2026-12-23, positive: v1.4.0), append-cost spike with a second writer and a pinned WAL reader | none |
| **36.1** | Verifier on the fixture | C-5 | 36.0: its tests are the fixture |
| **36.2-A** | **Dormant infrastructure**: `maos-tlog`, table definitions, cycle code, signer trait, the opener (not wired) | Nothing is created in a Host; a log stays exactly as before | 36.0, 35.1: needs the fixture bytes to reproduce and the E35 table |
| **36.2-B** | **Scrub hooks**: receipts and chain, epoch, sealed protocol and recovery, `VACUUM INTO`, `secure_delete` via the opener and its gate, WAL truncate rule; v1.4.0: the column rewrite of a full-body scrub and its reader audit | Behave as today while the store is dormant (the column rewrite excepted), maintain it when active; REQ-34, 92, 93 | 36.2-A: needs the tables and the trait; before activation so no head can exist without them |
| **36.2-B2** | **Expiry hooks**: state machine, archive and whole-range verification against a signed root, tiles, receipts, sealed-id delete, durability check | Same behaviour rule; REQ-38, 39 | 36.2-A and 36.2-B: same file (`rotation.rs`), same tables; before activation |
| **36.2-C** | One signature object | AD-2 type, manifest dual-write, Rust verifier checks; `verify-segments` slice follows decided OD-5 | 36.0, 35.1: independent of A and B (different files) |
| **36.2-D** | **Activation**: signer state, backfill and receipt, the cycle task, interlock triggers, continuity detection, `new-origin`, host keys, `checkpoint_coverage` row, paired benchmark | A running Host signs a head | 36.2-A, B, B2, C: switching on signing only when the hooks and the signature object are in |
| **36.3** | Real run verified off-Host | Export with the publication lock, trust file, journey, claim row | 36.1, 36.2-D: needs the verifier and a signing Host |
| **36.4** | Extends last month | `--consistent-with`, tiles, `evidence_since_unavailable` | 36.3 |
| **36.5** | Retention floor never breaks the audit | Floor, status states, preflight finding, simulated-clock tests | 36.2-B2, 36.3 |
| **36.6** | Replay | C-7 | 36.3: consumes its bundle |
| **36.7** | Release evidence | C-9 | 35.1; acceptance needs 36.1 |

**Kernel ledger forecast:** 0 tokei per story.

## Story acceptance

Copy-ready per story. Each line is a check the story must pass; "fixture" means a case in `crates/maos-eval/fixtures/evidence-core-v1/`.

**36.0** (baseline, fixture, spike)
- Positive and negative **vectors** for: the envelope files outside the inventory; `nodes_sha256` and `gaps_sha256` (the empty list included); REAL (`real_bits`); the raw 32-byte commitment field; the leaf-count size with a leading gap (ids 1 to 100 gone, id 101 live: size 2).
- **v1.4.0:** the contract's check vector reproduced by `generate.py` as a salt record and as a `pc` record with its receipt; a changed committed column (`row_mismatch`); a salt record without a committed field and a `pc` record with one (`format`); a salt record whose latest receipt carries a `pc` (`format`); a TEXT payload as `text_hex`; a replaced row leafed with the scrub constants; every file in the byte forms of the contract's `encodings`; expected files with the five verdict keys.
- **v1.4.1 (before the freeze):** the 29 cases of `fixture.cases_added_v1_4_1`; the 22 changed expected files of `fixture.expectations_changed_v1_4_1`; one run per case (the pc companion becomes `commitment_check_vector_pc`); four new trust files; the manifest projection vector set; `--against-contract` passes on 166 cases (149 plus 17 added after the lens review); the README states no reading of its own and points to the contract keys.
- `oversize_total` and `line_too_long` are **generated or sparse cases run with lowered limit flags**, not 128 GiB or 16 MiB files.
- Fixtures (resume): `resume_receipt_valid_exit_3`, `resume_receipt_bad_signature`, `resume_receipt_abandoned_unknown`, `resume_receipt_key_retired`, `abandoned_head_inconsistent_with_supplied_head`. Fixtures: a receipt from a key retired at a size below the row's leaf index; the unleafed-row edge (`pc = none`, `signed_at_size`); the backfill receipt under a retired key; exit 3 with `leaf_count_at_backfill` above 0 and **no** gaps; exit 0 on a fresh Host; a manifest with an unknown field; `no_verified_rows`.
- Spike: second writer and a pinned WAL reader present; the effective `synchronous` and `secure_delete` recorded; the trace of every writer of the id columns (done 2026-12-23, positive: the fixture is written to v1.4.0). The append-cost spike ran on 2026-12-24 and failed the backfill load at a 20 ms gap; v1.5.0 answers it and 36.2-D re-measures (below). Its `backfill@200` result is information, not the proof.

**36.1** (verifier)
- Every fixture verdict, exit status and class; hostile-input cases; the Ed25519 vector file shared with the Rust test; `check-verifier-independence` and `evidence-clean-room` green only if run.
- **v1.4.0:** the two record shapes, the class precedence, the class-to-exit map and the verdict keys of the contract.
- **v1.5.1:** the 14 cases of `fixture.cases_added_v1_5_1` (white space and escapes pass; empty witness list; invalid `created_at`; backfill digest with no gap; two expiry receipts, bad then good; foreign manifest algorithm; null `signatures`; float under an unknown manifest key; BLOB payload as `{hex}`; resume above the head and at the head with another root; receipt number of 21 digits; reason-2 gap overlapping the previous record; `--consistent-with` naming a note inside the bundle, `trust_inside_bundle`). No earlier case changes.
- **v1.4.1:** the order of checks of `verifier.procedure` with its two stop rules; null `counts` as ruled; the frozen flag spellings; the manifest projection vector set.

**36.2-A** (dormant)
- **Pace (v1.5.0)**, with an injected clock and no sleeping: a backfill window starts at least 200 ms after the previous window ended, for a window that took 500 ms and for a discarded attempt; steady windows start at least 20 ms apart, start to start; a cycle after `backfill_done` uses the steady gap; the production constants are asserted, not a test value; no Host key sets either; the gap does not change with appender activity (no idle shortcut); an intermediate head after exactly 100 windows and at the target if that comes first.
- **Resume (v1.5.0)**, cycle code on a temporary database: kill after any window; the cycle resumes at `leafed_through_id` up to `backfill_target_id`, windows leafed after the last head reuse their stored salts, a window blocked by a `tlog_op` stops later heads and not earlier ones.
- After A alone, assert: no `tlog_state`, no signer state file, no cycle task, no triggers, no advertised head; ordinary rotation, scrub and expiry behave exactly as before. The claim is "no evidence head issued", not "offline verification passes".

**36.2-B** (scrub hooks)
- Scrub races a window, row unleafed and leafed (deterministic interleavings).
- Sealed scrub: refused with no key before any change; key removed after phase `shredded` (recovery stalls, `degraded_erasure_recovery`, export refuses, earlier windows continue); kill before and after each phase and between the two renames, requiring the **exact receipted replacement**, a matching manifest and a cleared `tlog_op`, including a **multi-principal** kind 28 or 29 reseal.
- `check-log-openers` fails on an unlisted `Connection::open`.
- `scrub_wal_pending` with a pinned foreign reader, retried on the next tick.
- A second scrub after a `none` series (the `none` then `pc` chain); the receipt chain and `scrub_seq` contiguity.
- Raw byte scan of database, WAL and segment after a scrub on a post-upgrade fixture; the pre-upgrade fixture as the documented negative case.
- Lock order: kill each lock holder in turn; no hung waiter; a live and a sealed scrub from a separate process.
- **Column rewrite (v1.4.0):** a full-body scrub, live and sealed, leaves the scrub constants in the five committed columns and the tombstone in the body, in one statement, dormant and active; a dimensional scrub leaves the five columns; leaf and heads are unchanged; a repeated scrub writes the same constants; the byte scan finds none of five sentinel values, index pages included.
- **Never targets and readers (v1.4.0):** no row with a protected intent is rewritten, live or sealed; one test per reader of the contract's audit list; the forget replay still answers when its completion row was not scrubbed, and the forget runs again when it was.
- **Documented negative cases (v1.4.0):** a principal id only in a header column triggers no scrub; the forget completion row keeps its replay key.

**36.2-B2** (expiry hooks)
- Kill at each expiry state; a missing source manifest at `unlinking`; the archive missing or mismatched prevents **either** unlink.
- A damaged ragged edge or salt is rejected **before** either unlink (`retention_nodes_mismatch`).
- A hold **before** the authorising transaction stops it; a hold **after** it does not and recovery finishes.
- A previously scrubbed row in the range is reconstructed from its saved commitment, not from a deleted salt.
- A retained earlier head after expiry (size 3 inside a 1,024 block) and a two-generation expiry export and verify.
- `transparency_log_sealed_ids` rows are released; `retention_durability` below FULL.

**36.2-C** (signature object)
- Dual-write manifests verify under an old reader; stripping `signatures` from a dual-written manifest cannot raise a count (a document with only a block is read as a legacy one); an empty `signatures` list is no valid signature, never a fallback to the block and never `format` (v1.4.2).

**36.2-D** (activation)
- Activation with existing data and then a restart; no head before it.
- **Kill between the first-activation writes**: after the bootstrap marker only; after the marker and `tlog_state`; between the first checkpoint transaction and the signer write (database ahead, promoted to `active`); each restarts or completes activation with no continuity break and the same `log_id`. And the contrast: signer file in phase `active` with `tlog_state` deleted stays `checkpoint_continuity_broken`.
- **`resume`**: refuses without `--abandon-later-heads` when the resumed size is below the database's latest signed size (`checkpoint_resume_would_abandon`); writes the signed resume receipt; moves higher checkpoint rows to `tlog_checkpoint_abandoned`; `--since` for an abandoned head answers `evidence_since_unavailable` (reason `abandoned`); a bundle after resume carries the receipt and the verifier prints the resume and exits 3.
- **Signer state matrix** (C-11): database ahead after a kill between a window and the head; a crash between the checkpoint transaction and the signer write (idempotent re-sign); signer absent, torn, ahead; restart after rotation, after a reseal and after expiry (none may break continuity); database-only, state-only and paired restores in both copy orders.
- `resume --head` accepts only a head the database reproduces; `new-origin` on a log that already has scrubbed rows and expired ranges.
- Key rotation round trip: `trust-file` emits the retired key with `valid_through_size`.
- `degraded_continuity` and `degraded_segment_files` shown; expiry waits.
- Five downgrade outcomes (C-11 table), each at its documented detection point.
- Two offline commands (`checkpoint_cycle_busy`) and recovery after the lock owner dies.
- Rotation trigger: false rotation with a small tail **and missed rotation with a large tail**, before and after bulk scrubs; if the estimate crosses the trigger either way, measure rotatable usage instead.
- **Backfill (v1.5.0)**, gap injected so the test runs in seconds: activation on a pre-filled log writes `backfill_target_id` in the transaction that creates `tlog_state`; status `degraded_backfill` with progress; export refused with `checkpoint_backfill_incomplete` and, before the first head, `evidence_export_no_head`; expiry waits; rows appended during the backfill are leafed only after the receipt and lie above `leaf_count_at_backfill`; kill before and after the first head: the first rebuilds, the second resumes with no second backfill and no continuity break; the one backfill receipt carries the leaf count at the target and the resulting bundle verifies with exit 3; a fresh Host signs its receipt and first head in its first cycle.
- **Paired benchmark on the real implementation (v1.5.0), the proof of record for the cadence.** The committed harness (`audit_append_harness`, `compare`) drives the real cycle task, not the spike patch, at the production constants (steady 20 ms start to start, backfill 200 ms after the end of a window), with a second writer and a pinned reader, over a pre-filled log sized by the harness's formula at 5,120 rows a second (about 6 million rows). The rule of `docs/testing/e36-audit-baseline.md` is unchanged: five pairs, counterbalanced, allowed regression max(10%, spread) per measure, median paired regression at most 10%, no pass for a spike that beats the baseline beyond the allowed regression. Both `steady` and `backfill` must pass on the same machine class (OD-10); the report is committed to that record. A failure stops 36.2-D for an operator decision, and the next lever is a larger gap, never the 20 ms.

**36.3**
- Stop an exporter immediately before and immediately after it takes the shared lock; a live and a sealed scrub from a separate process; kill each holder; no public partial bundle; private `.partial` files removed after the exporter dies.
- The claim row carries the paired-restore silent fork, the separate-OS-principal precondition, the retired-key limit, backfill exit 3, receipt-not-authorisation; the README gives the backup order (signer state first, then the database).
- **v1.4.0:** the export ships a `pc` record with no committed column for every row with a `tlog_shred` entry, also after a dimensional scrub; the export warning names the five columns and the forget completion row; the claim row carries each erasure limit of C-10 and the verification cost.

**36.4**
- `--consistent-with` after a lawful scrub; a bundled earlier note without the flag; an earlier head inside an expired subtree; a pruned checkpoint (`evidence_since_unavailable`).

**36.5**
- Floor 184; expiry at the configured age (retain at day 185 under 365, expire after, retain a held segment); observed span and rotation blockers reported.

**36.6** and **36.7**
- Replay: three states, exits 3 to 6, missing evidence unflaggable, `held_at_backfill` labelled, an erased or replaced row compares time, pid and boot only and names the intent as unverifiable (v1.4.0); release: inventory, closed-world classes, offline verification, `--require-evidence`.

## Review resolutions

Round 2 (re-reviews of v1.1.0). CR code, TR trust, ER erasure; "P" partly, "N" not resolved, "NB" new blocker, "NM" new major.

| Id | Finding | Resolution in v1.2.0 | AD |
|---|---|---|---|
| CR-B2 (P) | Ten-node cap | Exact tiles of `[start, m)` and `[m, end)`, no cap; size 3 inside a 1,024 block frozen | 30 |
| CR-B4 (P) | Check, sign, rename not serialised | Shared publication lock around final check and rename; scrub takes it exclusively | 35 |
| CR-B5 (N) | Old expiry unlinks before the trigger fires | Downgrade mutation unsupported; detected at start from signer state; `new-origin` ends continuity; trigger kept as a guard | 36 |
| CR-B6 (P) | Missing manifest at `unlinking`; hold revalidation | Archive and verify before unlink; destination must match; holds re-checked each transition | 30 |
| CR-M8 (P) | Intent recorded too late | `tlog_op` in the first transaction with phases | 35 |
| CR-M9 (P) | Size vs rowid | Head size is the leaf count; frozen with the gap example | 25, 26 |
| CR-M10 (P) | Ownership and durability | `tlog.cycle.lock`; `synchronous` verified and `wal_checkpoint(FULL)` before unlink; spike adds a second writer and a pinned reader | 26 |
| CR-M11 (P) | Evidence pages keep the trigger up | Counter over all evidence tables | 26 |
| CR-M14 (P) | Pre-upgrade scrub labelled original; keyless scrub | `held_at_backfill`; `tlog_unreceipted` hint | 25, 34 |
| CR-NB1 | Signing live before hooks | Dormant A, hooks B, activation D | 36 |
| CR-NB2 | Ragged nodes unverified | Whole range recomputed against a covering signed root before any unlink | 30 |
| CR-NB3 | Index lists itself | Envelope files outside the inventory | 28 |
| CR-NM | Receipt digest bytes; sealed-id delete; REAL | Canonical encodings and empty vector; delete kept; REAL tag `0x02` | 25, 28, 30 |
| TR-NB1 | A1 resets the tree store | Signer state outside the database; extension only; no silent re-backfill; threat table restated | 36 |
| TR-NM1 | Backfill receipt rules; pre-tree passes as exit 0 | Digest encoding; exactly one; indices below the boundary; `held_at_backfill`; exit 3 | 28 |
| TR-NM2 | A3 mixed; receipts overread | A3a and A3b; receipt attests the act | Threat model |
| TR-NM3 | Trust file gaps | `use` rules, unknown fields refused; receipt bounds; one signature for receipts and index | 27 |
| TR-minor | Zero verified rows; repeated scrub `pc`; edge nodes | `no_verified_rows`; `pc` restated; whole range verified | 28, 25, 30 |
| ER-NM1 | `sealed_pending` global; no key | Refuse sealed scrub without key up front; overlapping windows only; durable op record; stuck state shown | 35 |
| ER-NM2 | Claim false for pre-upgrade data | Claim scoped to data deleted after the upgrade; pre-upgrade fixture as negative case; overwrite pass not built | 35 |
| ER-M1 (P) | Opener chokepoint; TRUNCATE liveness | `open_log_connection` plus `check-log-openers`; 30 s bounded wait then `scrub_wal_pending` | 35 |
| ER-M4 | `pc` recorded when? | First scrub that finds a salt; later receipts restate it | 25 |
| ER-M5 (P) | Limits not numeric | Numeric defaults and flags | 29 |
| ER-M6 | `y ≥ p` | Rust loader rejects | 27 |
| ER-minor | Reseal wording; index use; receipt rollback | Spelled sequence; `use: receipt` covers the index; receipt chain | 35, 27, 25 |

**Round 3 (final reviews of v1.2.0; v1.3.0).**

| Id | Finding | Resolution | Place |
|---|---|---|---|
| CR-B5 | Registry digest false-breaks on rotation; checks after mismatch miss old expiry | Registry digest dropped; signer keeps version, checksum, `log_id`, size, root, frontier, keys; database stores the signed size and frontier in the checkpoint transaction; segment files are a separate startup check with `degraded_segment_files`, reconciled with a pending `tlog_op` | C-11, contract `signer_state` |
| TR-S1 | Signer ahead, database ahead, absent and torn state undefined | Comparison table; database ahead normal; idempotent re-sign; stored salts reused | C-11, C-2 step 6 |
| TR-S2 | `new-origin` the only exit | `resume --head` re-establishes the signer only when the database reproduces the supplied head | C-11 |
| TR-S3, S4 | Paired restore and OS-principal precondition unstated | Threat table row, claim row, backup order, separate principals | Threat model, C-11, C-12 |
| TR-S5 | Key rotation unspecified; receipt bound unit wrong | Rotation procedure with stopped-at sizes; bound is leaf index, `signed_at_size` for unleafed rows and the backfill receipt; inclusive boundary | C-3, C-11 |
| TR-S6 | Exit 0 for an upgraded Host | Exit 3 whenever `leaf_count_at_backfill` is above 0 | C-4, threat table |
| CR-B6 | Irreversible deletion point | `receipted` is the authorising transaction, holds re-read inside it; archive failure prevents either unlink | C-6 |
| CR-B4 | Lock order and recovery | One stated order; exporter never waits holding adapter locks; recovery takes the erasure lock first; `.partial` cleanup | C-10 |
| CR-M8 | `shredded` phase not reproducible | `tlog_op` carries the intent id, exact replacement bodies and staged names; hashes verified before advancing | C-10 |
| CR-M9 | Stale size and `sealed_pending` rules; stalled window | Stale contract keys removed; stalled window stops later heads | C-2, contract |
| CR-M14 | Replay vs `held_at_backfill` | One rule: bound to the bytes held at backfill, labelled | C-7, contract |
| AD-25/27 | Commitment typing; position unit | Raw 32-byte exception named; leaf-index mapping | C-1, C-3 |

**The 36.0 pre-freeze gate (v1.4.0).**

| Id | Finding | Resolution | Place |
|---|---|---|---|
| G-1 | The gate of C-1 came back positive: `correlation_id` is derived from the forgotten principal and from the acting operator; `from_spirit_id` and `to_spirit_id` can hold a peer-supplied, unconfigured alias; `intent` a peer-supplied string; `capability_token` presented bytes | All five move inside the commitment; `row_v1` holds seven clear fields and the commitment; version ids stay at v1 | C-1, AD-25, contract `leaf_and_tree` |
| G-2 | Moving bytes alone leaves the columns readable in the scrubbed row | A full-body scrub rewrites them in the same statement; a dimensional scrub keeps them; never-targets and lookups stated; reader audit in 36.2-B | C-10, AD-35 |
| G-3 | The sweep matches bodies only; the forget completion row keeps a digest of the principal; side tables are untouched | Disclosed as limits in the claim wording and the claim row; the sweep is not redesigned in this epic | C-10, C-12 |
| G-4 | Bytes a fixture author would have to guess: receipts JSON, the index and its signature, typed JSON, record shapes, the verdict JSON, class exits, the consistency file | One definite choice each in the contract, marked v1.4.0 | C-4, C-5, contract `encodings` |
**Fixture review before the freeze (v1.4.1).** F rows answer the fixture author's readings (README R1 to R24), B rows the blind review.

| Id | Finding | Resolution | Place |
|---|---|---|---|
| F-1 (R1, R18) | Rows were counted as verified under a head, an index or a root that had failed | One order of checks with two stop rules; `counts` null without an authenticated head and a reproduced root | C-5, contract `verifier.procedure`, `json_verdict` |
| F-2 (R5, R19, R20, R3) | No class for a refused trust file or container; depth limit classed two ways; flag spellings open | `input_unreadable` for both refusals; every limit is `input_limit`; seven flag spellings frozen | C-5, contract `class_exit`, `hostile_input` |
| F-3 (R7, R10) | A failed resume receipt was listed like a verified one; a backfill receipt past its key bound still counted | Only authenticated receipts count or are listed | C-4, contract `receipts`, `json_verdict.resumed` |
| F-4 (R14 to R17) | Missing positions and misordered ids had no rule that a verifier must apply | Structure, id rule and root gate, each with its class | C-4, contract `evidence_bundle.accounting` |
| B-1 | The manifest's signed bytes could only be inferred from one example | Ordered projection, omission rules, two worked preimages, a vector set | C-3, contract `signature_list.segment_manifest.projection` |
| B-2 | Id continuity had no class: a verifier could ignore it and match every case | Predecessor from 0; `gap_unexplained` for missing ids, `format` for repeated or descending ones; four cases | C-4, contract `id_rules` |
| B-3 | Origin equality and the binding of a receipt to its row were not required | One origin across trust file, index, notes and receipts; a scrub receipt joins on both identifiers; an unused receipt authorises nothing | C-3, C-4, contract `origin_equality`, `receipts.unused` |
| B-4 | Extra, repeated and unknown signature lines were undefined | Unknown lines ignored, a key counts once, order unchecked, grammar strict | C-3, contract `checkpoint_note`, `counting.head_policy` |
| B-5 | Rules no case exercised: member digests, use per key, envelope files in the inventory, tar and gzip that must pass, equal-size consistency | 29 cases added, 22 expected files changed | contract `fixture.cases_added_v1_4_1`, `expectations_changed_v1_4_1` |
**The append-cost spike (v1.5.0).** No row changes a fixture byte, a frozen encoding, a receipt text, a verdict class or an exit status.

| Id | Finding | Resolution | Place |
|---|---|---|---|
| P-1 | Backfill at a 20 ms gap failed the append bound (paired +24.1% P50, +41.0% P99, +20.0% throughput against 10%); steady passed | Backfill windows start 200 ms after the previous ended; steady unchanged | C-2, AD-26, contract `window_gap` |
| P-2 | The spike measured spacing start to start, so the 20 ms run was nearly back to back windows (window about 41 ms) | The rule is a gap after the end; the claim is stated for the measured spacing and the measured machine and load only | C-2 |
| P-3 | The 200 ms result was information only | 36.2-D re-measures steady and backfill on the real implementation with the committed harness and rule; that is the proof of record | Story acceptance 36.2-D |
| P-4 | A backfill of hours had no durable target and no restart rule | `tlog_state.backfill_target_id`; resume after the first head; before it at most 100 windows are redone | C-2, C-11, contract |
| P-5 | Rows appended during a backfill are covered only when it ends | Disclosed in status, the threat table and the claim row; no change to heads or verdicts | C-2, C-12 |
| P-6 | An idle Host could backfill faster | Not adopted; fixed gap, one constant | AD-26 |

**Rulings on the refined stories and the 36.2-A review (v1.6.0).** None changes a fixture byte, a frozen encoding, a receipt text, a class or an exit status of the verifier.

| Id | Finding | Resolution | Place |
|---|---|---|---|
| S-1 | Opener in `maos-iac` cannot serve `maos-audit` | Defined in `maos-tlog`, re-exported | contract `log_openers`, `story_rulings_v1_6_0.r1` |
| S-2, S-3 | Sealed protocol needs a table on a dormant Host; key check came after requests | `tlog_op` alone may exist dormant; key first; requests and markers inside the protocol | r2, r3 |
| S-5 | Expiry needs a covering head a dormant Host cannot have | Today's expiry plus the durability check until activation | r5, `retention.eligibility` |
| S-12 | Replay had no trust input, no label place and a silent exit change | `--trust`, stderr labels, `BREAKING.md` | `replay` |
| T-12 | After a long backfill the steady cycle runs back to back for about 70 s | Backlog above 16 windows uses the backfill gap | `window_gap.steady_backlog` |
| S-N | Journey home, hello-spirit, export during a pending op | Existing job and artifact; rows not a directed task; `evidence_export_erasure_open` | r-n1 to n3 |

**Last pass before the freeze (v1.5.1).** Two reviews of the first verifier build and the rulings of Main. No row changes an encoding, a signed byte, a receipt text, a class name or an exit status.

| Id | Finding | Resolution | Place |
|---|---|---|---|
| Z-1 | A tar member of 8 GiB or more cannot be read; 64 GiB per member was unreachable in tar form | tar and tar.gz stop at 8 GiB - 1, larger bundles are directories; producer refuses, verifier `input_unreadable` | contract `hostile_input.tar_member_size` |
| Z-2 | The JSON-lines form was stated but never enforced | Binds the producer; the verifier reads any valid JSON; one passing case | contract `encodings.json_lines.verifier_reading` |
| Z-3 | Index witness list and `created_at` checked by shape only | Equal to the notes in `files`, a real date; `format`; one failing case each | contract `index_fields` |
| Z-4 | A wrong `gaps_sha256` passed when no gap was shipped | Always compared; `gap_unexplained` | contract `receipts.backfill_receipt_rules` |
| Z-5 | The verdict depended on receipt order | Any matching receipt that passes the manifest checks accepts the range | contract `accounting.range` |
| Z-6 | The key bound was said to limit all receipts | Three kinds declare `signed_at_size` themselves; sentence corrected in the threat model and the claim row | C-3, contract `threat_model`, `receipt_key_bound` |
| Z-7 | Manifest entry algorithm, `signatures: null`, floats under dropped keys, `{hex}` payloads, a reason-2 gap beside the id rule | One smallest rule each; known Rust differences stated | contract `segment_manifest`, `hostile_input.json`, `rows_jsonl.row.payload`, `accounting` |
| Z-8 | A resume receipt was printed without any check against the head; receipt numbers had no length cap | Above the head, or at the head with another root, is `format`; 20 digits | contract `receipts` |
| Z-9 | E36-REQ-102 and -103 said "always print" | Printed once the head is authenticated | 36.1 story |

**First builders of 36.1, 36.2-C and 36.7 (v1.4.2).** None changes a fixture byte or verdict.

| Id | Finding | Resolution | Place |
|---|---|---|---|
| V-1, V-3 | "No string beginning maos" and "no shared import" cannot hold | Allowed strings named; producer names refused; shared source, not imports | C-5, contract `independence_gate` |
| V-2, V-5 | The fixture runner had no allowed place; the clean room named one Python and showed every case to the verifier | Runner under `tests/`; one container per case under 3.9 and 3.12 with identical results | contract `files_allowed`, `clean_room_job` |
| V-9 | E36-REQ-23 asked for a verdict per row and no output carried one | Runs of verified rows and single lines in the default report; `--rows`; additive verdict keys | C-5, contract `verifier.row_report`, `json_verdict.other_keys` |
| V-4 | One gzip member cannot be checked exactly without `zlib` | ISIZE rule accepted, limit stated; allow-list unchanged | contract `hostile_input.gzip_one_member` |
| V-6 | A fixed 64 MiB cap; `head_size` on a late exit 2; extra verdict keys | The cap becomes the limit `document_bytes` with a flag; the other two accepted | contract `limit_flags`, `json_verdict` |
| S-7 | Story and acceptance row said an empty `signatures` list is `format` | No valid signature, no fallback; stripping holds for dual-written manifests | contract `segment_manifest.empty_list`, `stripping_signatures` |
| R-8 | Generator, sums files and the release script's runtime described wrongly | Described as built | C-9, contract `release_evidence` |

Round 1 resolutions stand as recorded in v1.1.0 except where the tables above supersede them.

**Rejected this round:** preventing downgrade mutation; a pre-upgrade overwrite pass; a leaf per row; a permanent global pending flag; deferring receipts; chaining receipts into the tree (the tree cannot commit later receipts; the chain plus the signed inventory is the defence).

## Open questions

| Id | Disposition |
|---|---|
| E36-OQ-1 to -6, -8, -11 | Settled (AD-25 to AD-29, AD-31, AD-32) |
| E36-OQ-7 | PRD OD-2 to OD-5, OD-9 |
| E36-OQ-9, -10, -12 | PRD OD-10; OD-7, OD-8; OD-11 |

**Operator decision register.** No row is open: OD-1 to OD-4, OD-11, OD-12 and OD-15 were decided by the operator, 2026-12-24. OD-10 is an assumption, not a ruling; the operator started 36.0 on 2026-12-23 with the development workstation assumption stated and can change it. Decided rows below were decided by the operator, 2026-12-23. **Architect decisions of v1.4.0** (Winston, 2026-12-23; not operator rulings, no new OD id): the five columns inside the commitment; the column rewrite of a full-body scrub; the forget sweep left as it is with its limits disclosed. The operator can overturn the second and the third without touching a frozen byte; the first is frozen with the fixture.

| Id | Decision | Recommendation or ruling | Affected story |
|---|---|---|---|
| OD-1 | Disk at capacity | Decided by the operator, 2026-12-24: A, conditional bound with an explicit degraded status | 36.5 |
| OD-2 | Floor | Decided by the operator, 2026-12-24: B, 184 days | 36.5 |
| OD-3, OD-4 | Unset; below-floor upgrade | Decided by the operator, 2026-12-24: A, keep forever and read unbounded; A, refuse at boot with `preflight --upgrade` naming it first | 36.5 |
| OD-5 | `verify-segments` with no key | Decided by the operator, 2026-12-23: A, non-zero and signatures not checked | 36.2-C |
| OD-6 | Default policy | Decided by the operator, 2026-12-23: A, Ed25519 and one valid signature, written by `trust-file` and used for absent Host keys | 36.1 |
| OD-7, OD-8 | SLSA level; signing | Decided by the operator, 2026-12-23: A, offline Build L1; A, SBOM and provenance in `SHA256SUMS` signed by the release key. Hosted attestation and L2 are a separate later decision | 36.7 |
| OD-9 | Erasure inside the floor | Decided by the operator, 2026-12-23: A, scrub with a signed receipt | 36.2-B, 36.5 |
| OD-10 | Baseline machine | Assumed, not decided: development workstation; changeable by the operator | 36.0 |
| OD-11 | Spirit | Decided by the operator, 2026-12-24: `hello-spirit` | 36.3 |
| OD-12 | Export during open erasure | Decided by the operator, 2026-12-24: A, refuse with a typed code | 36.3 |
| **OD-13** | Live scrub with no audit key | Decided by the operator, 2026-12-23: A, proceed unreceipted with non-pass `scrub_unreceipted`; sealed scrubs refuse up front | 36.2-B |
| **OD-14** | `principal_id` in kind-11 markers | Decided by the operator, 2026-12-23: A, change new markers to the forget intent id if 36.2-B's search finds no consumer; else B, keep and disclose | 36.2-B |
| **OD-15** | Backfill pace | Decided by the operator, 2026-12-24: A (2026-12-24); backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story. Design text: A, backfill windows start 200 ms after the previous one ended (steady 20 ms unchanged), proved on the real implementation in 36.2-D; the alternatives and their cost are in AD-26 | 36.2-A, 36.2-D |

## Assumptions

- [ASSUMPTION A1 (riskiest): window commits at the stated cadence keep append bounds with a second writer and a pinned WAL reader present. v1.5.0: measured once in the 36.0 spike (20 ms backfill failed, 200 ms information inside every bound), valid for that machine and load only; 36.2-D re-measures on the real implementation. Levers: a larger gap, then a per-window salt key.]
- [ASSUMPTION: the backfill times of C-2 (3.3 to 3.9 min for 1 million rows, 55 to 67 min for 17 million, 3.0 to 3.7 h for 56 million) are computed from one spike session's window cost; the status shows the measured rate.]
- [ASSUMPTION: estimates of rows, bytes, microseconds per row are not measured.]
- [ASSUMPTION: a trigger calling an unregistered function fails a statement (Main confirmed UPDATE and DELETE on SQLite 3.46; `INSERT OR REPLACE` is not caught); the design relies on the trigger only as a guard.]
- [RESOLVED in v1.4.0: the assumption that no writer puts a principal id in `from_spirit_id`, `to_spirit_id` or `correlation_id` was false (the 36.0 trace); those three columns, `intent` and `capability_token` are inside the commitment.]
- [ASSUMPTION: the six clear columns carry no principal id. `frame_id` of a cross-host frame is 16 bytes a peer may have chosen (`transparency_log.rs:601-617`, `:769`); it stays clear because receipts, replay and the scrub key on it. The 36.0 trace did not cover the clear columns.]
- [ASSUMPTION: every reader of the five columns answers for a rewritten row as it does for a tombstone body today. Read for the task and ask readers only; 36.2-B audits the rest (contract list) and stops for a design revision if one needs a column.]
- [INFERENCE: the forget completion row holds no principal text in its body (target written as `memory:redacted`, `crates/maos-bin/src/operator_wiring.rs:329-334`; the report stored as a byte array, `operator_door.rs:4146`), so its own forget does not select it.]
- [ASSUMPTION: `secure_delete` clears freed index cells as it clears table cells (the `correlation_id` index); 36.2-B's byte scan checks it.]
- [ASSUMPTION: an existing file-lock helper exists; if not, 36.2-A adds a small one.]
- [ASSUMPTION: one Host log is covered; shard logs and `approval_decision_log` are boundaries.]
- [ASSUMPTION: no id hole inside a segment except registry-explained ones.]
- [ASSUMPTION: Python 3.9 or later on the auditor's machine.]
