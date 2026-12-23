---
title: "Epic 36 Evidence core — epic technical design"
template: arch-epic
label: "Epic Technical Design"
version: 1.3.1
category: delivery
status: final
created: "2026-12-23"
updated: "2026-12-23"
code_revision: bb3b83bf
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
reviewed: "Two rounds of three independent reviews (code and lifecycle, trust, erasure and verifier) on v1.0.0 and v1.1.0. Every blocker and major of both rounds is in the Review resolutions tables. No review of v1.2.0 has run. Main tested one downgrade behaviour on SQLite 3.46 (INSERT OR REPLACE on an existing id succeeds without the guard function); no other behaviour in this design was run."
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
| A change between append and first leafing | No (unsigned window) | No | n/a | n/a |
| Origin and log id | A new origin needs an operator action; an A1 that resets the tree store is refused by the signer | A2 can mint one | n/a | Trust on first use |
| **`resume`**: the operator rewinds the signer to a head the database reproduces | Not available to A1 | **A2 can resume to any head the database reproduces and abandon the heads above it**; the receipt `maos.receipt.resume.v1` names the resumed head and the last abandoned one, so an auditor sees it, and an auditor holding an abandoned head sees `inconsistent_head` | Holds (signed receipt) | Nothing holds |
| **A restore of the database and the signer state together (or a snapshot revert of both)** | **Does not hold**: a silent fork under the same origin; only an auditor holding a later head sees it (E37 truncated-tail work). Back up the signer state first, then the database | Does not hold | n/a | n/a |

**Out of band.** Whoever supplies the trust file or the verifier decides the verdict; the onboarding page says to obtain both from a channel the Host does not control and compare the printed key ids.

**Where limits are stated.** The claim row (`RELEASE-HOLDS.md`, C-12) and the verifier's own output (C-5): "signed by the Host's own key", "rows below index N held as at backfill", "consistency with an auditor-held head not checked", "origin and log id are Host-chosen", "not externally witnessed", "freshness not established".

## Codebase grounding

Read at `bb3b83bf`; unchanged rows from v1.0.0 and v1.1.0 are kept short. New facts verified in this round are marked (new).

| Seam | Live code | What it means here |
|---|---|---|
| Row shape | 12 data columns plus rowid (`crates/maos-iac/src/adapter/transparency_log.rs:633-646`); SQLite does not enforce storage classes; the segment digest already handles NULL, INTEGER, REAL, TEXT and BLOB (`crates/maos-audit/src/segment.rs:128-161`) (new: REAL) | The leaf encodes every storage class including REAL (AD-25) |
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
- **Row leaf.** `leaf = SHA-256(0x00 || row_v1)`; `row_v1` is `MAOSROW1`, `u64be(insertion_id)`, eleven columns as typed values, and then the payload commitment as **32 raw bytes with no tag and no length: the one exception to typed values** (a BLOB tag and length would give every row a different leaf). Typed values: `0x00` NULL; `0x01 || i64be` INTEGER; `0x02 || 8 bytes IEEE-754 big-endian bit pattern` **REAL** (lossless; JSON carries `{"real_bits": "<16 hex>"}`); `0x03 || u64be len || bytes` TEXT (raw bytes); `0x04 || u64be len || bytes` BLOB. Fixed fields are length-checked (`frame_id` 16, `salt` 16, `pc` 32), violation is `format`.
- **Payload commitment.** `pc = SHA-256("maos.tlog.payload.v1" || 0x00 || salt(16) || payload)`, salt random per row, kept only in the tree store.
- **Gap leaf.** `SHA-256(0x00 || "MAOSGAP1" || u64be(after_id) || u64be(last_id) || u8(reason) || evidence(32))`; reason 1 `expired_before_tree`, reason 2 `unexplained`.
- **Immutable.** A scrub changes no leaf and no head; a saved head stays consistent (E36-REQ-29).
- **Scrub** (live): one transaction: read the salt if any; compute `pc`; **insert `tlog_shred(pc)` only if absent** (the commitment is recorded by the first scrub that finds a salt); delete the salt; bump `mutation_epoch` (always); sign the receipt; rewrite the payload; append the marker.
- **Receipt chain.** `scrub_seq` starts at 1 and is contiguous; each receipt carries `pc` (`none` while the row has never been leafed, else the `tlog_shred` value, restated in every later receipt), `replacement_sha256`, and `prev_replacement_sha256` (`none` for seq 1). A series may start with `pc = none` and later carry a `pc`; the verifier uses the highest `scrub_seq`, requires the series to be contiguous from 1 and the chain to link.
- **Payload states.** `original` (leafed after the first checkpoint, no receipt); **`held_at_backfill`** (index below `leaf_count_at_backfill`, salt present, no receipt: held as at backfill, which may be a pre-upgrade redaction, not necessarily original content); `replaced` (receipt with `pc = none`, shipped payload hashes to the receipt); `erased` (receipt with `pc`, `pc`-only record).
- **Verdicts.** `verified` for `original`, `held_at_backfill`, `replaced`; `scrubbed` for `erased`; `failed: row_mismatch`, `scrub_unrecorded` (no receipt for a `pc`-only record), `scrub_unreceipted` (the Host recorded a keyless scrub, see below).
- **Keyless live scrub (OD-13).** The scrub proceeds, no receipt is written, and a row is added to `tlog_unreceipted` in the same transaction; the export ships those ids in `unreceipted.jsonl`, an **unsigned hint** that can only add a failure. A party able to delete the hint can hide the flag; that is stated. A keyless **sealed** scrub is refused before anything changes (C-10).
- **Retained after a scrub, visible in every bundle:** `insertion_id`, `frame_id`, `timestamp_ns`, `spirit_pid`, `boot_nonce`, `kind`, `intent`, `origin`, `from_spirit_id`, `to_spirit_id`, `correlation_id`, `capability_token`, and `pc` (unopenable once the salt is gone). [INFERENCE: none is a principal id; 36.0 greps every writer of the three id columns and a column found to carry one moves inside the shredded commitment before the fixture freezes.] Kind-11 markers carry `principal_id` today (`transparency_log.rs:2120-2123`): OD-14.
- **Side tables** are outside the tree. **First leafing:** a change before it is invisible (unsigned window).
- **Serves:** E36-REQ-10, -23, -29 to -31, -34, -35, -92, -93.

### C-2 — Tree store, cycle, backfill and append-path cost (AD-26)

- **Tables** (live log database): `tlog_state`, `tlog_salt`, `tlog_shred`, `tlog_gap`, `tlog_node`, `tlog_expired`, `tlog_checkpoint`, `tlog_receipt`, `tlog_unreceipted`, `tlog_op` (durable operation records, C-10). `tlog_node` holds the root of every completed aligned 1024-leaf subtree (about 50 KB per million rows with overhead, kept for ever); leaf hashes are not stored (rejected: about 45 MB per million rows for ever, so bytes grow after expiry).
- **The cycle owner.** Exactly one cycle runs per database: it holds an exclusive `flock` on `<audit dir>/tlog.cycle.lock`. The daemon takes it at start; `export-evidence` and `checkpoint` are door verbs, so a running Host serves them; an offline command takes the lock itself and a second runner gets `checkpoint_cycle_busy`. Appenders and the other writers are not blocked by it.
- **Cycle steps.** (1) Capture the **target id** (highest committed insertion id) at start. (2) Read a window of up to 1024 rows with the raw reader of `maos-iac` (storage classes and raw bytes; sealed rows from registry segment files under the adapter gate, only while the registry is read and the files are opened). (3) Compute outside any lock; rows already leafed but not yet signed **reuse their stored salts**. (4) In **one SQLite write transaction** re-read `leafed_through_id`, `mutation_epoch`, `registry_generation` and the `tlog_op` rows whose id range **overlaps this window**, and install the window only if all are unchanged and none overlap; otherwise discard and redo (three attempts a tick). (5) At most one window per 20 ms. (6) When the frontier's leaf count covers the target, sign the note at that **leaf count** and, **in one transaction**, insert the `tlog_checkpoint` row and set `tlog_state.signed_size`, `signed_root` and `signed_frontier`; then write the signer file (C-11). During backfill an intermediate head is published every 100 windows.
- **A stalled window is not skipped.** A head covers a contiguous prefix of leaves, so a window blocked by a pending `tlog_op` cannot be passed over to sign a later prefix: windows before it continue and heads are signed up to it; windows after it wait, status shows `degraded_erasure_recovery`, and rows beyond are tail.
- **Rotation trigger.** `rotation_due` subtracts `tlog_state.store_bytes`, a counter of **all** evidence tables (salts, shred rows and receipt bodies, nodes, checkpoints, ops, plus 48 bytes of overhead per row), maintained in the same transactions. Test: scrub a million leafed rows and the trigger does not move; a small live tail above a large store does not rotate.
- **Backfill** (activation only, C-12): reads in insertion order across segments and the live file; an expired registry row becomes a reason-1 gap leaf, an unexplained id hole a reason-2 gap leaf; at the high-water row it signs **exactly one backfill receipt** and sets `backfill_done`. A fresh Host signs a receipt with `leaf_count_at_backfill = 0` and no gaps. Expiry waits for `backfill_done`. Estimates (not measured): a 10 GB log of about 17 million rows reads once in 20 to 60 s, takes about 5.5 minutes throttled, adds about 400 MB of salts.
- **Append-path cost.** Append is unchanged. A1 (riskiest): window commits at that cadence keep P50, P99 and throughput inside the bound. The 36.0 spike measures it **with a second process writing and a pinned WAL reader present** and records the effective `synchronous` and `secure_delete`. Lever: a per-window salt key, giving up per-row shredding, with an operator note.
- **Durability before destruction.** Before any unlink the Host reads `PRAGMA synchronous` on the writing connection and refuses destructive operations below FULL (`retention_durability`), then forces the receipt durable with `wal_checkpoint(FULL)` and fsyncs the archived manifest and its directory.
- **Crash cases:** as v1.1.0 (tail; atomic window; sign after window; atomic checkpoint insert; disk full).
- **Serves:** E36-REQ-03 to -07, -10 to -12, -38, -85, -86, -117 to -125.

### C-3 — The note, the evidence subkey, key ids, the trust file and the policy (AD-27)

Unchanged from v1.1.0 except:
- **Trust-file `use`** is a non-empty list of `checkpoint`, `receipt`, `manifest`; an empty list, an unknown value or an unknown field is refused. **`use: receipt` covers receipts and the bundle index.** `required_signatures` applies to heads; receipts, the index and manifests each need **one** valid signature from a pinned key of the right use; a threshold of 2 does not protect receipts (stated in the claim row).
- **Key bounds.** `valid_through_size` is a **leaf count**: positions `0 … valid_through_size − 1` are covered, so the inclusive boundary is *leaf index below the bound*. `retired` applies to heads and receipts. Every receipt carries `signed_at_size`, the leaf count of the last head signed when the receipt was signed. The position checked is: for a scrub receipt with a `pc`, the **leaf index** of the row (`index` in `rows.jsonl`, never the insertion id: with ids 1 to 100 compacted into a gap, id 101 is leaf 1); for an expiry receipt, the range's **last leaf index**; for a scrub receipt with `pc = none` (the row was not yet leafed) and for the backfill receipt, `signed_at_size`, whose boundary is *at most the bound*. A receipt that fails is `key_retired`. A retired key stays pinned while receipts it signed must verify; a leaked retired key can forge receipts at or below its bound for as long as it stays pinned: stated in the claim row. Manifest keys carry `retired` and no size bound.
- **Ed25519 loaders:** the Rust trust-file loader also rejects a public key with `y ≥ p`, so the Python and dalek verdicts cannot differ on the vector set.
- **Serves:** E36-REQ-08, -22, -26, -61, -62, -68 to -70, -91, -100 to -104.

### C-4 — The bundle, receipts and accounting (AD-28, AD-34)

- **Files.** `evidence.json` (index) and `evidence.json.sig` are **envelope files**: required, not listed in the inventory. The index's `files` inventory lists every **other** member exactly once with sha256 and bytes; a member not in the inventory is `format`; the signature covers `maos.evidence-index.v1\n` and the sha256 of the index bytes. The other members: `checkpoint.note`, `rows.jsonl`, `receipts.jsonl`, `unreceipted.jsonl` (unsigned hint), `manifests/` (retained and expired segments), optional `earlier.note`, `consistency.json` (informational), `audit-bundle.v1.json`.
- **Records.** `row` (typed JSON values, `payload` base64, `leaf`, one of `salt` or `pc`), `gap`, `range`.
- **Receipts** (frozen texts in the contract): `scrub` (adds `prev_replacement_sha256`), `expiry`, `backfill`, **`resume`** (`maos.receipt.resume.v1`: `log_id`, `resumed_size`, `resumed_root`, `abandoned_size` and `abandoned_root` or `unknown`, `signed_at_size`). A resume receipt is valid with one signature from a pinned receipt-use key; its checked position is `signed_at_size`; the verifier prints it and, because continuity was interrupted, **exits 3** where it would have exited 0. **Canonical digests:** `nodes_sha256 = SHA-256( for each node in leaf order: u64be(size) || 32-byte hash )`; `gaps_sha256 = SHA-256( for each reason-1 gap in leaf order: u64be(leaf_index) || u64be(after_id) || u64be(last_id) || u8(reason) || 32-byte evidence )`. The empty list hashes to `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`; further vectors come with the 36.0 fixture.
- **Backfill receipt rules.** **Exactly one** is required; absent or duplicated is `evidence_required_missing`. Every reason-1 gap's leaf index must be below `leaf_count_at_backfill`. A reason-2 gap is `gap_unexplained` always.
- **Range rules and the others** as v1.1.0 (receipt plus manifest, whole-segment ranges, canonical maximal decomposition).
- **Exit statuses (frozen).** `0` full coverage: every position accounted, no failure, **`leaf_count_at_backfill` is 0** (a Host whose tree began with its log) **and no resume receipt is present**. **`3` pass with attestation only for the history below the backfill boundary**: every other rule satisfied, **whenever `leaf_count_at_backfill` is above 0**, with or without reason-1 gaps, because every row below the boundary is held as at backfill. `1` a failure class. `2` could not run, read or limit. **Zero verified or scrubbed rows with a positive head size is `no_verified_rows`** (non-pass, exit 1). Expired ranges backed by a receipt and manifest do not change the exit.
- **Export procedure.** Refuse while an erasure is open (OD-12). Catch up to a target; force a checkpoint; stream rows from one snapshot; recompute the root and compare; write `.partial`; sign the index and the file digests in private; then take the **publication lock** (AD-35) in shared mode, re-check eligibility (no erasure intent open, no `tlog_op` pending, `mutation_epoch` and `registry_generation` unchanged), and `rename`; release. A failed re-check discards the bundle and retries once, then refuses `evidence_export_raced_erasure`.
- **Serves:** E36-REQ-15 to -19, -23, -24, -27, -35, -38, -72 to -75, -83, -84, -105.

### C-5 — The standalone verifier (AD-29)

As v1.1.0 (stdlib-only Python, classes, payload states, consistency rules, always-printed limits, Ed25519 rules, independence gate, clean room, fixture) with these changes:
- **Classes added:** `no_verified_rows`, `evidence_required_missing` (also for the backfill receipt), `limit`. **Payload state `held_at_backfill`.** The printed backfill line is **mandatory** (exactly one receipt); absent is `evidence_required_missing`.
- **Numeric limits (defaults, flag-overridable, printed at start):** tar members 4,096; per-member bytes 64 GiB; total uncompressed bytes 128 GiB (above the 10 GB, 17-million-row case of C-2); line length 16 MiB; JSON depth 16; integer digits 20 (`i64` is 19 digits plus sign); receipts per file 10,000,000. Fixtures `line_too_long` and `oversize_total` use these values.
- **REAL values:** accepted only as `{"real_bits"}`; a bare JSON float stays refused.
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

As v1.1.0. Replay and the verifier are different commands with their own exit tables: replay keeps 3 (legacy refused), 4 (tail refused), 5 and 6 (accepted); the verifier's exit 3 means a pass resting on the backfill attestation. Erased and replaced rows are `payload_unverifiable`. **A `held_at_backfill` row binds the replay entry's payload to the bytes held at backfill, labelled as such** (the entry is replayable, and the output says those bytes are as held at backfill, which may be a pre-upgrade redaction and not the original); `original` rows bind as before.

### C-8 — Control rows (AD-31)

`checkpoint_coverage` and `audit_retention`, both `closed`. Fault-injection lists in the contract grow with C-10 and C-6.

### C-9 — Release evidence (AD-33)

As v1.1.0.

### C-10 — Mutation protocol, erasure hardening and publication (AD-35)

- **One connection opener.** `maos_iac::adapter::transparency_log::open_log_connection(path, role)` is the only function that constructs a `rusqlite::Connection` to the log, a segment or a staged copy. It sets `secure_delete=ON`, the busy timeout, WAL for the live file and, when the store is activated, registers `maos_tlog_writer()`. `cargo xtask check-log-openers` scans the crates that touch these files (`maos-iac`, `maos-audit`, `maos-cli`, `maos-bin`) and fails on any `Connection::open*` of a log or segment path outside an allow-list (`xtask/log-openers.toml`: file, function), the pattern of E35's `check-outbound-sites`.
- **Sealed scrub protocol** (durable from the first transaction):
  1. **Refuse up front without the sealer or key** (the pre-change behaviour, `rotation.rs:1399`), before any state change.
  2. **First transaction:** shred, receipts, epoch bump **and** a `tlog_op` row `(op_id, kind=reseal, seq, id range, phase=shredded, the forget intent id, the exact replacement bodies per frame id (the redacted bodies that will be live), the staged file names)`. Recovery **verifies each stored replacement's SHA-256 against the receipt's `replacement_sha256` before advancing**, and a kind 28 or 29 replacement is reproduced from these inputs, not recomputed from the principal.
  3. Stage the replacement: copy, `UPDATE` with `secure_delete` on, **`VACUUM INTO` a new file**, fsync, check the rowid-to-frame-id mapping and row count against the old file, remove the intermediates; record `phase=staged` with the new file digest. **The staged names were recorded in step 2**; if a staged artifact is missing at recovery it is recreated from the old file (still present until the renames) and the stored replacements.
  4. Sign the manifest, stage it, record `phase=manifest_staged` with its digest.
  5. Rename file, rename manifest; then in one transaction update the registry, bump `registry_generation` and **delete the `tlog_op` row**.
  Boot recovery reads `tlog_op` and resumes from its phase (`shredded`: restage; `staged`: restage manifest; `manifest_staged` or later: redo the renames idempotently by digest). Tests: kill before and after each phase and between the two renames.
- **Pending scope.** A pending `tlog_op` excludes the windows overlapping its id range and, because a head covers a contiguous prefix, the heads beyond it (C-2). If recovery cannot finish (key removed after `shredded`, damaged staging), status shows `degraded_erasure_recovery`, export refuses, windows before the stall continue.
- **Lock order (one, stated).** (1) the **erasure flock** `tlog.erasure.lock`; (2) the rotation `gate()`; (3) `erasure_holds`; (4) the adapter mutex `inner`; (5) the SQLite write transaction. A scrub, live or sealed, takes (1) **first and blocks for it before holding anything else**. The **cycle flock** `tlog.cycle.lock` is independent: its holder takes (2) to (5) only, never (1), and a scrub never waits for it; a forced checkpoint after a scrub runs after the scrub released (1). **An exporter takes the shared (1) only after releasing every adapter lock**: its final eligibility check reads through a read-only connection, never through `inner`, so it cannot hold something a scrub needs while waiting for it. **Boot recovery takes (1) exclusively before it touches a `tlog_op`.** No code waits for a flock while holding (2) to (5).
- **Private artifacts.** The exporter writes `<out>.partial` with mode 0600 and removes it on every error path; every export, status and boot also removes stale `*.partial` files of dead exporters, because releasing a flock does not delete a file that holds payloads and salts.
- **WAL truncate, bounded.** Scrub completion requests `wal_checkpoint(TRUNCATE)` and retries for up to 30 seconds (`audit_scrub_truncate_wait_secs`, default 30). Readers the Host controls (the cycle, the export snapshot) release their read snapshots between windows. If a foreign reader still blocks it, the erasure **completes** (it does not stay open) with status `scrub_wal_pending`, and the truncate is retried every policy tick; the claim wording below covers the interval.
- **Publication lock.** `<audit dir>/tlog.erasure.lock`, an advisory `flock`. A scrub (live: around its transaction; sealed: from the first transaction to the final one) takes it **exclusively**; export takes it **shared** only for the final eligibility check and the rename. A scrub that starts after the export's check waits for the rename; an export whose check comes after a scrub started waits for the scrub to finish and then re-checks, which fails the epoch comparison and discards the bundle. The in-process forget fence is kept as an early look only. This works across processes because the lock is a file lock; the epoch comparison is read under it.
- **Erasure claim, scoped.** After a scrub, the payload and the salt are not recoverable through SQLite, the evidence bundle or the Host's files **for data deleted after the upgrade**. They are not claimed unrecoverable for: data deleted **before** the upgrade (earlier rotations and resealed segments left payloads in free pages and freeblocks because `secure_delete` was never on; an overwrite pass is not built; a Host that needs one must rebuild the live file and its segments offline with `VACUUM INTO` into new files), raw media, filesystem snapshots, SSD wear levelling, backups, SIEM sinks, bundles exported before the scrub, or WAL frames until the truncate completes. The test passes on fixtures created after the upgrade; a pre-upgrade fixture is included as the documented negative case.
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

- **Dormant until the hooks exist.** 36.2-A adds the crate, the table definitions, the cycle code, the signer trait and the opener **without wiring any of it into the Host**: `tlog_state` is never created, no task runs, no head is signed, the triggers are not installed. 36.2-B installs the mutation hooks (scrub receipts, sealed protocol, expiry state machine, opener gate), each behaving exactly as before while the store is dormant, and maintaining it when active. **36.2-D activates**: creates `tlog_state` and the signer state, backfills, starts the cycle, installs the triggers and registers the function, in one step. Every story leaves a verifiable log: before 36.2-D no head exists and nothing is claimed; after it, every mutation maintains the evidence.
- **Journey** `crates/maos-journey-test/tests/evidence_core_36.rs` (steps in the contract).
- **Claim row** (`RELEASE-HOLDS.md`, 36.3; includes `resume` (an operator may rewind to a reproducible head and abandon later ones; the resume receipt and the verifier output show it), the paired-restore silent fork, backup order signer state first then database, the separate-OS-principal precondition for A1, the retired-key limit, and that the verifier exits 3 whenever history was backfilled): the threat table; a head attests what the store held when signed; the unsigned window; side tables outside; erased payloads are not verifiable and replaced rows verify only the replacement; pre-tree history attested as held at backfill (verifier exit 3); a retired key can forge receipts up to its bound; a receipt attests the act, not its authorisation; downgrade mutation unsupported and what it loses; shard logs, `approval_decision_log` and the Postgres target not checkpointed; the container image has no offline evidence; the erasure claim limits of C-10.

## Data schema and migrations

As v1.1.0 with: eleven `tlog_*` tables (`tlog_unreceipted`, `tlog_op`, `tlog_checkpoint_abandoned` added); the signer state file; `segments/expired/`; `tlog.cycle.lock` and `tlog.erasure.lock`; one host key more, `audit_scrub_truncate_wait_secs` (absent `default(30)`); the opener allow-list `xtask/log-openers.toml`. **Upgrade notes:** the first start after 36.2-D backfills; a downgrade is for appending and reading only, mutation under it is unsupported and ends continuity.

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
| Foreign WAL reader blocks truncate | B | Erasure completes, `scrub_wal_pending`, retried |
| Two offline commands | D | Second gets `checkpoint_cycle_busy` |
| Scrubbed million leafed rows | D | Rotation trigger unchanged |

**Code contention and lanes.** As v1.1.0 with 36.2-B and 36.2-D on `transparency_log.rs` and `rotation.rs` in that order: B edits hooks and the opener; D edits open (table creation, function registration, activation); 36.2-A touches neither.

## AI and probabilistic boundaries

None added.

## Invariants and decisions

### AD-25 — Typed row values and a salted commitment; leaves never change; the head size is the leaf count
- **Rule:** C-1. **Rejected:** unsalted hashes; re-signing; the sorted-frame-id root; a salt column; fixed-width UTF-8 encoding; **omitting REAL** (the segment digest already has it); using the rowid as the size.
- **Serves:** E36-REQ-10, -23, -29 to -31, -93.

### AD-26 — Frontier, node10 and salts in the log database; a targeted cycle under a database-scoped lock
- **Rule:** C-2. **Rejected:** a permanent leaf per row; a per-instance mutex as ownership; `store_bytes` that counts salts only; sizing a head by rowid.
- **Serves:** E36-REQ-03 to -07, -10 to -12, -38, -85, -86.

### AD-27 — Evidence subkey, name-free key ids, purposes and bounds, dual-written manifests
- **Rule:** C-3. **Rejected:** the base key for notes and receipts; a marker in the signed note; a list in v1 bundles; verifier defaults for the policy; an unbounded retired key for receipts.

### AD-28 — Raw rows, receipts, a signed index that excludes itself
- **Rule:** C-4. **Rejected:** SQLite files in the bundle; markers or manifest lists as evidence; the journal row as expiry evidence; one share figure; an index that lists its own digest.

### AD-29 — A stdlib-only Python verifier; numeric limits; Ed25519 rules agreed with the Rust loader
- **Rule:** C-5.

### AD-30 — Floor, a state machine that verifies against a signed root before it deletes, kept manifests, exact proof tiles
- **Rule:** C-6. **Rejected:** a ten-node cap (a size 3 inside a 1,024 block needs eleven nodes); comparing only level-10 nodes; deleting before the archive is verified; dropping the sealed-id delete.

### AD-31 — Both control rows `closed` — Rule C-8.

### AD-32 — Replay separates legacy, tail and missing evidence — Rule C-7.

### AD-33 — Release evidence per enumerated subject — Rule C-9.

### AD-34 — Every accepted absence carries evidence signed at the time of the act
- **Rule:** receipts (scrub with chain, expiry, backfill); a keyless live scrub proceeds with an unsigned hint and is a non-pass; a keyless sealed scrub is refused. **Limit:** a receipt attests the act, not its authorisation; A2 can sign anything.
- **Rejected:** deferred receipts; marker rows; a requirement of the key for every live scrub.

### AD-35 — Mutations are serialised, deletion is as physical as the claim, one opener
- **Rule:** C-10. **Rejected:** a global `sealed_pending`; a read-only downgrade by mode; an in-process fence as the publication barrier; an overwrite pass for pre-upgrade data (scoped out instead); an unbounded wait for the WAL truncate.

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

36.2 is now four stories. The reason for each dependency is in the right column.

| Story | Outcome | Content | After, and why |
|---|---|---|---|
| **36.0** | Baseline and golden fixture, by an author other than 36.1's | Baseline (committed-append counter, effective `synchronous`, `secure_delete`), fixture and generator, column-writer grep, append-cost spike with a second writer and a pinned WAL reader | none |
| **36.1** | Verifier on the fixture | C-5 | 36.0: its tests are the fixture |
| **36.2-A** | **Dormant infrastructure**: `maos-tlog`, table definitions, cycle code, signer trait, the opener (not wired) | Nothing is created in a Host; a log stays exactly as before | 36.0, 35.1: needs the fixture bytes to reproduce and the E35 table |
| **36.2-B** | **Scrub hooks**: receipts and chain, epoch, sealed protocol and recovery, `VACUUM INTO`, `secure_delete` via the opener and its gate, WAL truncate rule | Behave as today while the store is dormant, maintain it when active; REQ-34, 92, 93 | 36.2-A: needs the tables and the trait; before activation so no head can exist without them |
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
- `oversize_total` and `line_too_long` are **generated or sparse cases run with lowered limit flags**, not 128 GiB or 16 MiB files.
- Fixtures (resume): `resume_receipt_valid_exit_3`, `resume_receipt_bad_signature`, `resume_receipt_abandoned_unknown`, `resume_receipt_key_retired`, `abandoned_head_inconsistent_with_supplied_head`. Fixtures: a receipt from a key retired at a size below the row's leaf index; the unleafed-row edge (`pc = none`, `signed_at_size`); the backfill receipt under a retired key; exit 3 with `leaf_count_at_backfill` above 0 and **no** gaps; exit 0 on a fresh Host; a manifest with an unknown field; `no_verified_rows`.
- Spike: second writer and a pinned WAL reader present; the effective `synchronous` and `secure_delete` recorded; the grep of writers of the three id columns.

**36.1** (verifier)
- Every fixture verdict, exit status and class; hostile-input cases; the Ed25519 vector file shared with the Rust test; `check-verifier-independence` and `evidence-clean-room` green only if run.

**36.2-A** (dormant)
- After A alone, assert: no `tlog_state`, no signer state file, no cycle task, no triggers, no advertised head; ordinary rotation, scrub and expiry behave exactly as before. The claim is "no evidence head issued", not "offline verification passes".

**36.2-B** (scrub hooks)
- Scrub races a window, row unleafed and leafed (deterministic interleavings).
- Sealed scrub: refused with no key before any change; key removed after phase `shredded` (recovery stalls, `degraded_erasure_recovery`, export refuses, earlier windows continue); kill before and after each phase and between the two renames, requiring the **exact receipted replacement**, a matching manifest and a cleared `tlog_op`, including a **multi-principal** kind 28 or 29 reseal.
- `check-log-openers` fails on an unlisted `Connection::open`.
- `scrub_wal_pending` with a pinned foreign reader, retried on the next tick.
- A second scrub after a `none` series (the `none` then `pc` chain); the receipt chain and `scrub_seq` contiguity.
- Raw byte scan of database, WAL and segment after a scrub on a post-upgrade fixture; the pre-upgrade fixture as the documented negative case.
- Lock order: kill each lock holder in turn; no hung waiter; a live and a sealed scrub from a separate process.

**36.2-B2** (expiry hooks)
- Kill at each expiry state; a missing source manifest at `unlinking`; the archive missing or mismatched prevents **either** unlink.
- A damaged ragged edge or salt is rejected **before** either unlink (`retention_nodes_mismatch`).
- A hold **before** the authorising transaction stops it; a hold **after** it does not and recovery finishes.
- A previously scrubbed row in the range is reconstructed from its saved commitment, not from a deleted salt.
- A retained earlier head after expiry (size 3 inside a 1,024 block) and a two-generation expiry export and verify.
- `transparency_log_sealed_ids` rows are released; `retention_durability` below FULL.

**36.2-C** (signature object)
- Dual-write manifests verify under an old reader; stripping `signatures` cannot raise a count; an empty list is `format`.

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
- Paired benchmark with a second writer and a pinned reader.

**36.3**
- Stop an exporter immediately before and immediately after it takes the shared lock; a live and a sealed scrub from a separate process; kill each holder; no public partial bundle; private `.partial` files removed after the exporter dies.
- The claim row carries the paired-restore silent fork, the separate-OS-principal precondition, the retired-key limit, backfill exit 3, receipt-not-authorisation; the README gives the backup order (signer state first, then the database).

**36.4**
- `--consistent-with` after a lawful scrub; a bundled earlier note without the flag; an earlier head inside an expired subtree; a pruned checkpoint (`evidence_since_unavailable`).

**36.5**
- Floor 184; expiry at the configured age (retain at day 185 under 365, expire after, retain a held segment); observed span and rotation blockers reported.

**36.6** and **36.7**
- Replay: three states, exits 3 to 6, missing evidence unflaggable, `held_at_backfill` labelled; release: inventory, closed-world classes, offline verification, `--require-evidence`.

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

Round 1 resolutions stand as recorded in v1.1.0 except where the tables above supersede them.

**Rejected this round:** preventing downgrade mutation; a pre-upgrade overwrite pass; a leaf per row; a permanent global pending flag; deferring receipts; chaining receipts into the tree (the tree cannot commit later receipts; the chain plus the signed inventory is the defence).

## Open questions

| Id | Disposition |
|---|---|
| E36-OQ-1 to -6, -8, -11 | Settled (AD-25 to AD-29, AD-31, AD-32) |
| E36-OQ-7 | PRD OD-2 to OD-5, OD-9 |
| E36-OQ-9, -10, -12 | PRD OD-10; OD-7, OD-8; OD-11 |

**Operator decision register.** OD-1 to OD-4, OD-11 and OD-12 remain open. OD-10 is an assumption, not a ruling; the operator started 36.0 on 2026-12-23 with the development workstation assumption stated and can change it. Decided rows below were decided by the operator, 2026-12-23.

| Id | Decision | Recommendation or ruling | Affected story |
|---|---|---|---|
| OD-1 | Disk at capacity | A, conditional bound | 36.5 |
| OD-2 | Floor | 184 days | 36.5 |
| OD-3, OD-4 | Unset; below-floor upgrade | keep; refuse at boot | 36.5 |
| OD-5 | `verify-segments` with no key | Decided by the operator, 2026-12-23: A, non-zero and signatures not checked | 36.2-C |
| OD-6 | Default policy | Decided by the operator, 2026-12-23: A, Ed25519 and one valid signature, written by `trust-file` and used for absent Host keys | 36.1 |
| OD-7, OD-8 | SLSA level; signing | Decided by the operator, 2026-12-23: A, offline Build L1; A, SBOM and provenance in `SHA256SUMS` signed by the release key. Hosted attestation and L2 are a separate later decision | 36.7 |
| OD-9 | Erasure inside the floor | Decided by the operator, 2026-12-23: A, scrub with a signed receipt | 36.2-B, 36.5 |
| OD-10 | Baseline machine | Assumed, not decided: development workstation; changeable by the operator | 36.0 |
| OD-11 | Spirit | `hello-spirit` | 36.3 |
| OD-12 | Export during open erasure | A, refuse | 36.3 |
| **OD-13** | Live scrub with no audit key | Decided by the operator, 2026-12-23: A, proceed unreceipted with non-pass `scrub_unreceipted`; sealed scrubs refuse up front | 36.2-B |
| **OD-14** | `principal_id` in kind-11 markers | Decided by the operator, 2026-12-23: A, change new markers to the forget intent id if 36.2-B's search finds no consumer; else B, keep and disclose | 36.2-B |

## Assumptions

- [ASSUMPTION A1 (riskiest): window commits at the stated cadence keep append bounds with a second writer and a pinned WAL reader present. 36.0 spike; lever: per-window salt key.]
- [ASSUMPTION: estimates of rows, bytes, microseconds per row are not measured.]
- [ASSUMPTION: a trigger calling an unregistered function fails a statement (Main confirmed UPDATE and DELETE on SQLite 3.46; `INSERT OR REPLACE` is not caught); the design relies on the trigger only as a guard.]
- [ASSUMPTION: no writer puts a principal id in `from_spirit_id`, `to_spirit_id` or `correlation_id`; 36.0 greps.]
- [ASSUMPTION: an existing file-lock helper exists; if not, 36.2-A adds a small one.]
- [ASSUMPTION: one Host log is covered; shard logs and `approval_decision_log` are boundaries.]
- [ASSUMPTION: no id hole inside a segment except registry-explained ones.]
- [ASSUMPTION: Python 3.9 or later on the auditor's machine.]
