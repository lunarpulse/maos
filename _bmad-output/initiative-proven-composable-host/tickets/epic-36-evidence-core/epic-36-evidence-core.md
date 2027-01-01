---
type: epic
title: "Evidence core"
parent: initiative-proven-composable-host
covers: [R2]
okrs: [OKR-2]
invariants: [INV-1, INV-4, INV-5, INV-6, INV-7, INV-8, INV-9, INV-10, INV-11, E36-INV-1, E36-INV-2]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md
  - docs/adr/ADR-072-audit-store-rotation.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core
refined: true
risk: high
status: done
---

# Evidence core

## Description

An auditor can verify a Host's log offline, on a machine that is not the Host, up to a signed head, with no outside party needed. This is E36 in the PRD's epic map. It owns signed checkpoints, the standalone verifier, the evidence bundle, verification on replay, the retention floor with bounded disk, and SBOM with SLSA provenance. It moves OKR-2 to Passable; Good and Excellent wait for E37.

## Outcome

An auditor can verify a Host's log offline up to a signed head, with no outside party needed.

## OKRs

| ID | Measure | Baseline | Passable | Good | Excellent | How Measured | Owning Stories |
| --- | --- | --- | --- | --- | --- | --- | --- |
| OKR-2 | Share of logged actions that verify offline up to the latest signed checkpoint | Rows unsigned until rotation; no anchor; replay does not verify | 100% up to the latest checkpoint, with the project's standalone verifier, read as the four conditions in Done when (this epic's ceiling) | Plus an external witness cosignature, and a truncated tail is detected in test (E37) | Verified by a tool this project did not write (E37) | A clean-room CI job verifies a real-run bundle on every `discipline` run, and the release process records the share per release | 36.2-D (counters), 36.3 (share) |

Counter-metrics held: log write latency and disk growth against the baseline taken in story 36.0.

## Invariants

Parent invariants binding here keep their parent ids; two are local. INV-2 and INV-3 do not bind: this epic adds no outbound path and hosts no foreign agent.

- **INV-1 — Kernel invariants:** The Host shall keep the kernel invariants I1 to I14 in force, including log before deliver (I2).
- **INV-4 — Verifiable offline:** Every evidence artifact this epic adds shall verify offline with a standalone verifier and name its signature algorithm.
- **INV-5 — Fail closed:** Every control this epic adds shall declare its failure mode and refuse the action it guards when it cannot decide.
- **INV-6 — No gaps in implementation:** No story shall close on a stub or on a claim without a re-derived witness; what is not built is a claim boundary.
- **INV-7 — No drift from the objectives:** Every story shall name the key result or invariant it moves.
- **INV-8 — Golden sets first:** No key result shall be graded by an evaluator whose golden set was not committed before the first story of the epic that moves it.
- **INV-9 — Kernel envelope:** Every story that grows `maos-kernel-core` shall be paired with size-optimisation work in the same story, within the 24,000-line ceiling.
- **INV-10 — Compatibility:** `ABI_VERSION` shall stay 1, with the LTS commitments in force and evidence already issued still verifiable.
- **INV-11 — Payloads out of the signed log:** The Host shall never write task text or payloads into signed, immutable records.
- **E36-INV-1 — Verifier independence:** The standalone verifier shall share no source code with the Host's checkpoint producer.
- **E36-INV-2 — No pass by absence:** IF the standalone verifier cannot read or check a needed input, THEN the standalone verifier shall exit non-zero and verify no row from that input.

## Requirements

The 210 active requirements of the epic PRD, with its ids and wording verbatim, grouped as the PRD groups them. Each id has exactly one owning story, shown in the Story Coverage Matrix. A story that needs a requirement it does not own consumes it as a test input and does not restate it. Operator decisions the PRD marks in a handle follow the PRD's recommended option; see Operator decisions.

### Story 36.0, before any other story

- **E36-REQ-01 — Baseline record first:** WHEN story 36.0 closes, the repository shall hold the baseline record: harness revision, workload, method, machine and results.
- **E36-REQ-02 — Golden fixture first:** WHEN story 36.0 closes, the repository shall hold the golden fixture: input bytes, expected verdicts for every case, and a manifest naming its revision.
- **E36-REQ-89 — Golden freeze gate:** IF a commit changes golden inputs or verdicts after story 36.0 closes without a new version id, THEN the `discipline` workflow shall fail.

### Counter-metrics held

- **E36-REQ-03 (OKR-2) — Append latency held:** WHILE the Host emits checkpoints at the default interval, the Host shall keep log append P50 and P99 latency within the baseline's regression bound.
- **E36-REQ-04 (OKR-2) — Append throughput held:** WHILE the Host emits checkpoints at the default interval, the Host shall keep committed appends per second within the baseline's regression bound.
- **E36-REQ-90 — Count commits:** The benchmark harness shall count an append only after its database commit, on both revisions.
- **E36-REQ-05 (OKR-2) — Disk growth held:** The Host shall keep audit bytes per row, including checkpoint data, within the disk regression bound of the baseline.

### Checkpoints

- **E36-REQ-06 — Signed head between rotations:** WHILE new rows are committed, the Host shall sign a checkpoint over all committed rows at least once per configured interval.
- **E36-REQ-07 — Off the append path:** The Host shall compute each checkpoint's tree and signature outside the log append transaction.
- **E36-REQ-08 — Signature list:** The Host shall sign each checkpoint with Ed25519, the signature type of the pinned audit key, in the signature list type of spine AD-2.
- **E36-REQ-09 — Witness marker:** The standalone verifier shall report `not externally witnessed` for each checkpoint that carries no witness cosignature.
- **E36-REQ-91 — Marker in the index:** The Host shall record `not externally witnessed` in the bundle index for each checkpoint without a witness cosignature.
- **E36-REQ-10 — One sequence across rotation:** The Host shall cover rows in sealed segments and in the live log as one ordered sequence by insertion id.
- **E36-REQ-11 — Interval setting:** The Host shall read the checkpoint interval from an additive host configuration key, with an absent key meaning the declared default.
- **E36-REQ-85 — Interrupted write:** IF a checkpoint write is interrupted, THEN the Host shall keep the previous checkpoint as the latest head.
- **E36-REQ-86 — Failed write:** IF a checkpoint write fails, THEN the Host shall advertise no head beyond the last committed checkpoint.
- **E36-REQ-12 — Key unavailable:** IF the audit key is unavailable at checkpoint time, THEN the Host shall keep appending rows and write a checkpoint-failed row.
- **E36-REQ-13 — Failure-mode rows:** The failure-mode table shall hold one row for the checkpoint control and one for the retention control, each naming a fault-injection test.
- **E36-REQ-14 — No payload in a checkpoint:** The Host shall write no task text and no payload into a checkpoint or a tree-store table.

### Evidence bundle and export

- **E36-REQ-15 — Cover before export:** WHEN the operator exports an evidence bundle, the Host shall first sign a checkpoint over every row committed at export start.
- **E36-REQ-16 — Bundle contents:** The Host shall write into each evidence bundle the rows, gap and range records, the covering note and the signed segment manifests.
- **E36-REQ-17 — No bundle without a head:** IF the Host cannot sign a covering checkpoint, THEN the Host shall refuse the export with a typed code and write no bundle.
- **E36-REQ-18 — Older bundles verify:** WHEN the standalone verifier reads a schema v1 bundle with no checkpoint, the standalone verifier shall report a status that is not the pass status.
- **E36-REQ-19 — Proof from an earlier head:** WHEN the operator names an earlier checkpoint at export, the Host shall include the proof that the covering checkpoint extends it.

### Standalone verifier

- **E36-REQ-20 — Clean-room run:** The standalone verifier shall complete a verification on a machine that is not the Host, as defined in Context.
- **E36-REQ-21 — Independence gate:** IF the standalone verifier imports outside the standard-library allow-list, loads code dynamically or names a producer path, THEN the `discipline` workflow shall fail.
- **E36-REQ-22 — Pinned trust only:** The standalone verifier shall accept a signing key only from the auditor's pinned key list, never from the bundle.
- **E36-REQ-23 — Per-row verdicts:** WHEN the standalone verifier checks a bundle whose head it authenticated and whose root it reproduced, the standalone verifier shall report a verdict for every row: in the default report verified rows as runs of consecutive leaf indexes and every other row on its own, and with `--rows` one line per row; otherwise it shall report no row verdict.
- **E36-REQ-64 — Totals:** WHEN the standalone verifier finishes a bundle whose head it authenticated and whose root it reproduced, the standalone verifier shall report the totals of verified, scrubbed and failed rows; otherwise it shall report no totals.
- **E36-REQ-24 (OKR-2) — Hundred percent to the head:** WHEN the standalone verifier checks the real-run bundle, the standalone verifier shall verify 100% of the denominator positions up to the head's tree size.
- **E36-REQ-25 — Distinct failure classes:** IF a signature, key, tree root, row, chain link or file format fails, THEN the standalone verifier shall exit non-zero and name the class.
- **E36-REQ-26 — Algorithm policy:** IF no verified signature line is from a pinned key with an accepted algorithm, THEN the standalone verifier shall refuse the checkpoint.
- **E36-REQ-68 — Signature threshold:** IF a checkpoint carries fewer valid signatures from pinned keys than the required count, THEN the standalone verifier shall refuse the checkpoint.
- **E36-REQ-70 — Host applies the policy:** The Host shall apply the accepted algorithms and the required valid-signature count from additive host keys whenever it verifies a checkpoint.
- **E36-REQ-72 — Every position accounted:** The standalone verifier shall account for each position up to the head's tree size as a verified row, covered scrub or signed expiry range.
- **E36-REQ-73 — Coverage gap fails:** IF a position is unaccounted or a gap is unexplained, THEN the standalone verifier shall exit 1 and name `gap_unexplained`.
- **E36-REQ-74 — Two shares:** WHEN the standalone verifier reports totals, it shall report the share of head size and the share of the accounted denominator, and list every excluded range.
- **E36-REQ-27 — Tail counted apart:** WHEN the standalone verifier reports totals and rows lie beyond the head's tree size, it shall report their count as unverified and exclude them from the verified share.
- **E36-REQ-28 — Freshness stated:** The standalone verifier shall print the head's tree size, signing time, the marker `not externally witnessed`, and that freshness is not established.
- **E36-REQ-29 — Consistency check:** WHEN given two checkpoints and the proof, the standalone verifier shall verify that the later head extends the earlier head, even across a lawful scrub.
- **E36-REQ-30 — Inconsistency reported:** IF the later head does not extend the earlier head, THEN the standalone verifier shall report an inconsistent head and exit non-zero.

### Fixture and freeze

- **E36-REQ-31 — Fixture content:** The golden fixture shall hold a checkpoint with Ed25519 signature lines, its inputs, and one expected verdict per case.
- **E36-REQ-71 — Threshold case:** The golden fixture shall include a checkpoint with fewer valid signatures than the required count, expecting refusal.
- **E36-REQ-75 — Coverage cases:** The golden fixture shall include a retained-expired-retained sequence that passes, and an unexplained missing segment and an empty export that fail.
- **E36-REQ-78 — Scrub consistency case:** The golden fixture shall include a saved head, a lawful scrub and a fresh export that pass, and an unrelated row change that fails.
- **E36-REQ-32 — Producer and verifier agree:** WHEN CI runs, the Host's checkpoint producer shall reproduce the fixture's checkpoint bytes.
- **E36-REQ-65 — Verifier meets the fixture:** WHEN CI runs, the standalone verifier shall return the expected verdict for every fixture case.
- **E36-REQ-33 — Freeze gate:** IF the frozen encoding changes without a new version id, or the kept previous fixture fails the dual-read test, THEN the `discipline` workflow shall fail.

### Erasure, retention and bounded disk

- **E36-REQ-34 — Scrub is receipted (OD-13):** WHILE the evidence key is available, the Host shall sign a scrub receipt in the same transaction as each scrub rewrite.
- **E36-REQ-35 — Unreceipted scrub fails:** IF a row's payload differs from its commitment and no valid signed receipt chain names it, THEN the standalone verifier shall fail the row.
- **E36-REQ-36 — Floor at boot (OD-2, OD-4):** IF `audit_keep_days` is set below 184 days, THEN the Host shall refuse to boot with the `host_config_setting` refusal.
- **E36-REQ-37 — Floor at expiry (OD-2):** The Host shall expire no sealed segment whose newest row is younger than the larger of `audit_keep_days` and the floor.
- **E36-REQ-79 — Expiry at the configured age:** WHEN a sealed segment's newest row is older than `audit_keep_days` and the floor and no hold names it, the Host shall expire it.
- **E36-REQ-80 — Holds keep segments:** The Host shall keep every sealed segment that holds a frame of a principal under legal hold or open erasure.
- **E36-REQ-92 — Leaf salt shredded:** WHEN an erasure scrubs a row with a leaf salt, the Host shall delete the salt and record the payload commitment with the rewrite.
- **E36-REQ-93 — Scrub leaves the tree alone:** WHEN an erasure scrubs a row, the Host shall leave every leaf and signed head unchanged.
- **E36-REQ-38 — Verifiable after expiry:** WHEN a sealed segment expires, the Host shall keep the tree data that later checkpoints need to verify every remaining row.
- **E36-REQ-39 — Expiry is covered:** WHEN the Host expires a sealed segment, the Host shall first hold a signed checkpoint covering that segment.
- **E36-REQ-40 — Disk bound under conditions (OD-1):** WHERE `audit_keep_days` is set and nothing prevents expiry, the Host shall keep audit bytes at or under the baseline record's bound.
- **E36-REQ-76 — Degraded retention shown (OD-1):** WHILE a hold, open erasure, rotation block or rotation refusal prevents expiry, audit status shall report degraded retention, its cause and segment span.
- **E36-REQ-41 — Unset means keep (OD-3):** WHERE `audit_keep_days` is unset, the Host shall expire no segment and report retention as unbounded.
- **E36-REQ-42 — Audit status:** WHEN the operator asks for audit status, the Host shall report bytes held, oldest retained row time, retention floor, expiry setting and latest checkpoint.
- **E36-REQ-43 — Upgrade report:** WHEN the operator runs `maos preflight --upgrade`, the report shall list an `audit_keep_days` value below the floor with its fix (OD-2, OD-4).

### Verification on replay

- **E36-REQ-44 — Check before replay:** WHEN the operator replays a bundle, `maosctl audit replay` shall verify the bundle signature and each entry against its covering checkpoint before replaying that entry.
- **E36-REQ-45 — Stop on failure:** IF an entry fails its signature or checkpoint check, THEN `maosctl audit replay` shall stop before that entry with a typed code and a non-zero exit.
- **E36-REQ-46 — Tail entries:** IF an entry lies beyond a validated head, THEN `maosctl audit replay` shall mark it `unverified_tail` and refuse with exit 4.
- **E36-REQ-131 — Tail accepted:** WHERE the operator passes the accept flag, `maosctl audit replay` shall replay `unverified_tail` entries and exit 6.
- **E36-REQ-129 — Erased rows:** WHEN an entry's payload was erased or replaced, `maosctl audit replay` shall mark it `payload_unverifiable`.
- **E36-REQ-130 — Strict run:** IF the entries are not a strictly increasing run, THEN `maosctl audit replay` shall reject the bundle before replaying any entry.
- **E36-REQ-81 — Missing evidence is not a tail:** IF a current-format bundle lacks evidence for an entry inside its tree size, THEN `maosctl audit replay` shall reject it before replaying any entry.
- **E36-REQ-82 — Legacy bundles:** WHEN `maosctl audit replay` reads a schema v1 bundle with no checkpoint marker, it shall refuse every entry as legacy with exit 3.
- **E36-REQ-132 — Legacy accepted:** WHERE the operator passes the legacy flag, `maosctl audit replay` shall replay legacy entries and exit 5.
- **E36-REQ-83 — Signed marker:** The Host shall write into each current-format bundle a signed index carrying `checkpoint_required`.
- **E36-REQ-84 — Marker is enforced:** IF a bundle carries that indication and lacks checkpoint evidence, THEN the standalone verifier shall exit non-zero.

### Receipts, trust input, hostile input and writer safety

- **E36-REQ-94 — Scrub receipt content:** The scrub receipt shall bind the frame id, the payload commitment (or none) and the SHA-256 of the replacement body.
- **E36-REQ-95 — Failure names:** The standalone verifier shall name `scrub_unrecorded` for a missing scrub receipt and `scrub_unreceipted` for an unsigned one.
- **E36-REQ-97 — Expiry receipt content:** The Host shall sign an expiry receipt binding range, row count, segment manifest digest, node digest, `keep_days` and time.
- **E36-REQ-98 — Evidence survives expiry:** The Host shall keep the signed manifest and the expiry receipt after it removes the segment.
- **E36-REQ-99 — Ranges need receipts:** The standalone verifier shall accept an excluded range only with a valid expiry receipt and the segment's signed manifest.
- **E36-REQ-100 — Backfill gaps need receipts:** The standalone verifier shall require exactly one backfill receipt listing every pre-tree gap below `leaf_count_at_backfill`, else report `evidence_required_missing`.
- **E36-REQ-101 — Empty head fails:** IF the head's tree size is 0, THEN the standalone verifier shall exit 1.
- **E36-REQ-102 — Principal printed:** The standalone verifier shall always print that the head is signed by the Host's own key and that origin and log id are Host-chosen.
- **E36-REQ-103 — Backfill boundary printed:** The standalone verifier shall always print the index below which rows were first attested at backfill.
- **E36-REQ-104 — Unchecked consistency printed:** WHEN `--consistent-with` is absent, the standalone verifier shall print that consistency with an auditor-held head was not checked.
- **E36-REQ-105 — Only the auditor's head counts:** The standalone verifier shall count only an auditor-supplied earlier head as consistency evidence.
- **E36-REQ-106 — Trust outside the bundle:** IF the `--trust` path lies inside the bundle directory, THEN the standalone verifier shall refuse it.
- **E36-REQ-107 — No verifier default:** The standalone verifier shall read the accepted algorithms and required signature count from the trust file and apply no default.
- **E36-REQ-108 — Keys pinned per use:** The standalone verifier shall pin keys per use (checkpoint, receipt, manifest), with an optional `valid_through_size` or `retired`.
- **E36-REQ-109 — Bad keys rejected:** IF a key is small-order, non-canonical, duplicate or does not match its id, THEN the standalone verifier shall reject the trust file.
- **E36-REQ-110 — Distinct keys counted:** The standalone verifier shall count distinct public keys toward the required signature count.
- **E36-REQ-111 — Evidence key:** The Host shall sign notes, receipts and the bundle index with a derived evidence key distinct from the key that signs manifests and bundles.
- **E36-REQ-112 — Input limits:** The standalone verifier shall enforce 4096 members, 64 GiB per member, 128 GiB in total, 16 MiB per line, depth 16 and 20 digits.
- **E36-REQ-113 — Strict parsing:** The standalone verifier shall require strict JSON, canonical base64 and safe tar paths and members.
- **E36-REQ-114 — No exception passes:** The standalone verifier shall map every exception to a failure class and exit 2 with `internal_error`, never to a pass.
- **E36-REQ-115 — Ed25519 rules:** The standalone verifier and the Rust verifier shall require s below L, canonical R and A, the cofactorless check, and rejection of small-order keys.
- **E36-REQ-116 — One vector file:** WHEN CI runs, one Ed25519 vector file shall pass in the Python verifier and in the Rust dalek test.
- **E36-REQ-117 — Epoch bumped:** The Host shall bump a persisted epoch on every payload mutation, including a scrub and a sealed replacement.
- **E36-REQ-118 — Windows commit on a steady epoch:** The Host shall commit a checkpoint window only if the epoch is unchanged and no sealed replacement is pending.
- **E36-REQ-119 — Export refused after a change:** IF a forget completed or the epoch changed since an export started, THEN the Host shall discard that export.
- **E36-REQ-120 — Target id:** The Host shall run each checkpoint cycle to a target id captured at its start.
- **E36-REQ-121 — Backfill heads:** WHILE backfill runs, the Host shall sign intermediate heads.
- **E36-REQ-122 — Expiry waits for backfill:** The Host shall defer expiry until backfill completes.
- **E36-REQ-123 — Unaware writers fail closed:** IF a binary unaware of the tree store writes the log, THEN the log database shall refuse the write.
- **E36-REQ-124 — Downgrade is detected, not prevented:** IF the registry, frontier or segment files changed outside the Host, THEN the Host shall sign no head and report broken continuity.
- **E36-REQ-125 — Old restore is visible:** WHEN an old backup is restored, the Host shall make the end of continuity visible.
- **E36-REQ-126 — Secure scrub:** The Host shall use `secure_delete`, `VACUUM INTO` and a WAL truncate for scrub and reseal.
- **E36-REQ-127 — Erasure claim bounded:** The erasure report shall claim only data deleted after the upgrade, unrecoverable through SQLite, the bundle and the Host's files.
- **E36-REQ-128 — Bounded only when clear:** Audit status shall report retention as bounded only when no degraded condition applies.

### Activation, signer state, expiry and scrub safety

- **E36-REQ-133 — Dormant until installed:** The Host shall sign no head and leaf no row until the scrub hooks, the expiry hooks and the signature object are installed.
- **E36-REQ-134 — Prior means survive:** The Host shall keep the log verifiable, in every release, by the means it had before.
- **E36-REQ-135 — Verifier exit codes:** The standalone verifier shall exit 0 only when `leaf_count_at_backfill` is 0 and no resume receipt is present.
- **E36-REQ-136 — No verified rows:** IF the head size is above zero and no row is verified or scrubbed, THEN the standalone verifier shall report `no_verified_rows` as a non-pass.
- **E36-REQ-137 — Size is the leaf count:** The checkpoint size shall be the leaf count, never an insertion id.
- **E36-REQ-138 — Held at backfill:** The standalone verifier shall verify a row leafed at backfill with a salt and no receipt as `held_at_backfill`, not as original.
- **E36-REQ-139 — Receipt chain:** The scrub receipts of one frame shall form a chain, with `scrub_seq` contiguous from 1 and each naming `prev_replacement_sha256`.
- **E36-REQ-140 — Commitment recorded once:** The first scrub that finds a salt shall record the payload commitment, and later receipts restate it.
- **E36-REQ-141 — Signer state outside the log:** The Host shall keep the signer's last signed size, root and frontier in a file outside the log database.
- **E36-REQ-142 — Heads only extend:** The Host shall sign a head only if it extends the signer's last signed head.
- **E36-REQ-143 — No second backfill:** IF the signer is active and the tree store is absent, THEN the Host shall report a continuity break and refuse to backfill.
- **E36-REQ-144 — New origin is explicit:** The Host shall start a new origin only by `maosctl audit new-origin`, which ends continuity with every earlier head.
- **E36-REQ-145 — Publication lock:** The Host shall serialise export publication against scrub start and completion across processes by the file lock `tlog.erasure.lock`.
- **E36-REQ-146 — Leaves checked before unlink:** Before any unlink, the Host shall verify every leaf of the range, edges included, against a covering signed root.
- **E36-REQ-147 — Proof material kept:** The Host shall store exact proof material for each retained checkpoint size inside an expired range.
- **E36-REQ-148 — Manifest archived:** The Host shall archive and verify the segment manifest before any unlink.
- **E36-REQ-149 — A new hold stops expiry:** IF a hold exists before the authorising transaction, THEN the Host shall stop the expiry.
- **E36-REQ-150 — Sealed scrub needs the key:** IF the evidence key is unavailable, THEN the Host shall refuse a sealed scrub before it starts.
- **E36-REQ-151 — Live scrub proceeds (OD-13):** IF the evidence key is unavailable, THEN the Host shall scrub a live row unreceipted and report `scrub_unreceipted`.
- **E36-REQ-152 — Durable scrub record:** The Host shall write a durable operation record in the first transaction of a sealed scrub.
- **E36-REQ-153 — Only overlapping windows wait:** Only checkpoint windows that overlap a sealed scrub's id range shall wait for it.
- **E36-REQ-154 — Boot recovery:** WHEN the Host boots, the Host shall resume an interrupted sealed scrub by phase.
- **E36-REQ-155 — One opener:** The Host shall open log and segment databases only through one opener that sets `secure_delete`.
- **E36-REQ-156 — Opener gate:** IF a source file calls `Connection::open` on a log or segment path outside the opener, THEN the `discipline` workflow shall fail.
- **E36-REQ-157 — Pending WAL truncate:** WHEN the WAL truncate does not finish within the bounded wait (default 30 s), the Host shall complete the erasure with status `scrub_wal_pending`.
- **E36-REQ-158 — Limits shown:** The standalone verifier shall print each limit in force and accept an override.
- **E36-REQ-159 — Strict trust file:** IF the trust file holds an empty value, an unknown value or an unknown field, THEN the standalone verifier shall reject it.
- **E36-REQ-160 — Receipt signatures:** The standalone verifier shall accept a receipt or the index only with one valid signature from a receipt-use key.
- **E36-REQ-161 — Key validity range:** The standalone verifier shall treat `valid_through_size` as a leaf count: a leaf index below it is valid.
- **E36-REQ-162 — Rust loader limits:** The Rust key loader shall reject a key whose y is not below p.
- **E36-REQ-163 — Envelope files:** The index and its signature shall be envelope files outside the index's own inventory.
- **E36-REQ-164 — Rotation trigger:** The Host shall not count evidence tables toward the rotation byte trigger.
- **E36-REQ-165 — Cycle lock:** The Host shall hold the file lock `tlog.cycle.lock` for each checkpoint cycle of a database.
- **E36-REQ-166 — Synchronous check:** Before any unlink, the Host shall check that `PRAGMA synchronous` is FULL.
- **E36-REQ-167 — Sealed ids released:** The Host shall release the sealed-id rows with the registry update.
- **E36-REQ-168 — REAL leaf encoding:** The leaf shall hash a SQLite REAL value in a log row as its 8-byte IEEE-754 big-endian bit pattern.
- **E36-REQ-169 — REAL in the bundle:** The Host shall ship a REAL value in the bundle as `{real_bits: 16 hex digits}`.
- **E36-REQ-170 — Bare floats refused:** The standalone verifier shall refuse a bare JSON number with a fraction or exponent.
- **E36-REQ-171 — REAL fixture case:** The golden fixture shall include the case `real_column_value`.
- **E36-REQ-172 — Signer file contents:** The signer file shall also hold version, checksum, `log_id` and, per key, its public key and the size at which it stopped signing.
- **E36-REQ-173 — Same transaction:** The Host shall store the signed size, root and frontier in the log database in the same transaction as the checkpoint row.
- **E36-REQ-174 — Signer ahead is a break:** IF the signer is ahead of the database, or the same size has a different root, THEN the Host shall report `checkpoint_continuity_broken`.
- **E36-REQ-175 — Missing state is a break:** IF the signer file is absent or corrupt, THEN the Host shall report `checkpoint_continuity_broken`.
- **E36-REQ-176 — Database ahead:** WHEN the database is ahead of the signer, the Host shall reconcile by recomputation.
- **E36-REQ-177 — Idempotent re-sign:** WHEN size and root match the signer's, the Host shall treat a re-sign as idempotent.
- **E36-REQ-178 — Stored salts reused:** The Host shall reuse the stored salts of rows that are leafed but not yet signed.
- **E36-REQ-179 — Segment files checked:** WHEN the Host starts, it shall report `degraded_segment_files` unless every registered unexpired segment exists with its recorded size.
- **E36-REQ-180 — Segment status keeps continuity:** A `degraded_segment_files` status shall not by itself end continuity.
- **E36-REQ-181 — Pending operation first:** The Host shall reconcile a pending `tlog_op` before the segment check.
- **E36-REQ-182 — Resume:** `maosctl audit resume --head <note>` shall re-establish the signer state only when the database reproduces the supplied head.
- **E36-REQ-183 — Seed change:** WHEN the seed changes, the Host shall record the old key's stop size and sign with the new key.
- **E36-REQ-184 — Retired keys in the trust file:** The Host shall emit `valid_through_size` for retired keys, and a `retired` flag with no size bound for manifest keys.
- **E36-REQ-185 — Where the bound is checked:** The standalone verifier shall check a receipt's key bound at its leaf index, the range's last leaf index, or `signed_at_size`, never an insertion id.
- **E36-REQ-186 — Receipt size:** Each receipt shall carry `signed_at_size`.
- **E36-REQ-187 — Backup order:** The Host's backup procedure shall save the signer state first and the database second.
- **E36-REQ-189 — Authorising transaction:** Before an expiry, the Host shall re-read holds and open erasures inside one durable authorising transaction.
- **E36-REQ-190 — Late hold:** IF a hold appears after the authorising transaction, THEN recovery shall still finish the expiry.
- **E36-REQ-191 — No unlink without an archive:** IF the archive is missing or mismatched, THEN the Host shall unlink neither source.
- **E36-REQ-192 — One lock order:** The Host shall take locks in one order: erasure flock, rotation gate, `erasure_holds`, adapter mutex, SQLite write.
- **E36-REQ-193 — Scrub locks first:** A scrub shall take the erasure flock first.
- **E36-REQ-194 — Exporter locks last:** An exporter shall take the erasure flock shared only after it releases adapter locks.
- **E36-REQ-195 — Recovery locks first:** Boot recovery shall take the erasure flock first.
- **E36-REQ-198 — Operation record:** The `tlog_op` record shall carry the forget intent id, the exact replacement bodies and the staged names.
- **E36-REQ-199 — Recovery checks hashes:** Recovery shall verify each replacement's hash against its receipt before it advances.
- **E36-REQ-200 — Pending stops heads:** A pending sealed operation shall stop later heads, since a head covers a contiguous prefix.
- **E36-REQ-201 — Export refuses while pending:** WHILE a sealed operation is pending, export shall refuse.
- **E36-REQ-202 — Raw commitment bytes:** The payload commitment shall be 32 raw bytes with no tag or length.
- **E36-REQ-203 — Held at backfill in replay:** WHEN `maosctl audit replay` reads a `held_at_backfill` row, it shall bind the entry's payload to the bytes held at backfill and label it so.
- **E36-REQ-204 — Degraded statuses:** Audit status shall report `degraded_continuity`, `degraded_segment_files` or `degraded_erasure_recovery` when its condition holds.
- **E36-REQ-205 — Silent fork recorded:** `RELEASE-HOLDS.md` shall record that restoring database and signer state together is a silent fork, and that signer separation needs two principals.
- **E36-REQ-206 — Receipt attests the act:** `RELEASE-HOLDS.md` shall record that a receipt attests the act, not its authorisation.
- **E36-REQ-207 — First activation:** WHEN the Host first activates the evidence store, it shall make a signer file in phase bootstrap durable before it creates the tree store.
- **E36-REQ-208 — Bootstrap continues:** IF the signer file is in bootstrap and no head is signed, THEN the Host shall continue the activation with the recorded log id.
- **E36-REQ-209 — Resume receipt:** WHEN the operator resumes, the Host shall sign a `maos.receipt.resume.v1` binding log id, resumed head, last abandoned head and leaf count.
- **E36-REQ-210 — Resume receipt shipped:** The Host shall ship the resume receipt in every later bundle.
- **E36-REQ-211 — Abandoned set:** WHEN the operator resumes, the Host shall keep each checkpoint above the resumed size in an abandoned set and advertise none.
- **E36-REQ-212 — No proof from abandoned heads:** The Host shall answer a request for proof from an abandoned checkpoint with `evidence_since_unavailable`.
- **E36-REQ-213 — Resume below the latest head:** IF the operator resumes below the database's latest signed size without an abandon flag, THEN the Host shall refuse with `checkpoint_resume_would_abandon`.
- **E36-REQ-214 — Resume shown:** WHEN a bundle carries a resume receipt, the standalone verifier shall print that continuity was resumed and which heads were abandoned.
- **E36-REQ-215 — Other exit codes:** The standalone verifier shall exit 3 for any other pass, 1 on failure and 2 if it cannot run.
- **E36-REQ-216 — Resume fixtures:** The golden fixture shall include `resume_receipt_valid_exit_3`, `resume_receipt_bad_signature`, `resume_receipt_abandoned_unknown`, `resume_receipt_key_retired` and `abandoned_head_inconsistent_with_supplied_head`.
- **E36-REQ-217 — Resume claim:** `RELEASE-HOLDS.md` shall record that a resume can rewind to a reproducible head and abandon later ones, shown by the resume receipt.

### Existing artifacts and gaps found in the code survey

- **E36-REQ-59 — Missing key and disk:** IF rotation is refused for lack of the audit key, THEN the Host shall write a rotation-refused row.
- **E36-REQ-60 — Erasure inside the floor (OD-9):** WHEN an erasure names rows younger than the floor, the Host shall scrub them regardless of the retention floor.
- **E36-REQ-61 — Schema v1 block as a list:** WHEN the standalone verifier reads a schema v1 signature block, the standalone verifier shall treat it as a one-element list under the algorithm policy.
- **E36-REQ-62 — Rust verifiers check the algorithm:** IF a signature block names an algorithm outside the accepted list, THEN `maosctl audit verify-bundle` and `verify-segments` shall refuse the artifact.
- **E36-REQ-63 — No key, no pass (OD-5):** IF `maosctl audit verify-segments` has no key to check signatures, THEN it shall exit non-zero and state that signatures were not checked.

### SBOM and SLSA provenance

- **E36-REQ-87 — Subject inventory:** The release process shall commit a subject inventory that names each primary subject and each evidence companion.
- **E36-REQ-47 — SBOM per subject:** The release process shall publish one SBOM in one named format for each primary subject, including the standalone verifier.
- **E36-REQ-48 — Provenance per subject (OD-7):** The release process shall publish SLSA provenance naming source revision, builder and build inputs for each primary subject, claimed as Build L1.
- **E36-REQ-49 — Signed (OD-8):** The release process shall list each SBOM and provenance file in the sums file of its subject (`SHA256SUMS` for binaries, `SHA256SUMS-packages` for packages, scripts and recipes) and sign each sums file with the release key.
- **E36-REQ-50 — Mismatch stops the release:** IF an SBOM or provenance statement names a digest other than its subject's, THEN the release job shall fail before publishing.
- **E36-REQ-51 — SBOM matches the build inventory:** IF a dependency in a subject's locked build inventory is missing from its SBOM, THEN the release job shall fail.
- **E36-REQ-88 — Empty inventory fails:** IF the dry run finds an empty inventory or a primary subject without SBOM and provenance, THEN the release job shall fail.
- **E36-REQ-52 — Offline verification:** The release verification script shall check the signature, digests and bindings of SBOM and provenance files with no network.
- **E36-REQ-53 — Rehearsal without publishing:** WHEN the release dry run executes, the release process shall generate and verify evidence for every primary subject and publish nothing.

### Compatibility, claims and exit

- **E36-REQ-54 — Kernel ledger:** Each story shall leave the measured `maos-kernel-core` tokei delta at zero or below, as `xtask kloc-check` measures it.
- **E36-REQ-55 — Claim rows:** WHEN a story closes or opens a claim, the story shall edit its `RELEASE-HOLDS.md` row, including the freshness boundary and the coverage boundary.
- **E36-REQ-56 — Feature shapes compile:** WHEN the epic exits, the `network`, `online-adapters` and `air-gap` feature shapes and the other shapes the workflow builds shall compile.
- **E36-REQ-57 — Full CI before built:** WHEN the last story of this epic lands, the `discipline` workflow shall show a successful result for every job on the reviewed revision.
- **E36-REQ-67 — No runner is not green:** IF a `discipline` job is skipped, cancelled or got no runner, THEN the epic shall count that job as not passed.
- **E36-REQ-58 (OKR-2) — Read per release:** WHEN the release bundle is assembled, the release process shall run the real-run verification and record the verified share.

## Constraints

- **E36-C1 — Frozen encoding (INV-10; spine AD-2, AD-10):** The checkpoint note text, leaf and node hashes, key id and signature line, receipt messages, evidence-key derivation, witness marker text, verdict vocabulary, bundle core, trust file, Ed25519 rules and the golden fixture shall change only under a new version id with a dual-read window and E37's agreement.
- **E36-C2 — Kernel ledger (INV-9; spine AD-1):** Each story shall leave the measured `maos-kernel-core` tokei delta at zero or below, and the forecast is zero in every story; a story that measures above zero re-homes or removes kernel production code in the same story.
- **E36-C3 — Additive host keys (INV-5; spine AD-15):** New operator settings shall be additive host-configuration keys, and an absent key shall mean closed or the declared default.
- **E36-C4 — Append path unchanged (INV-1; spine AD-10):** The log append path shall stay unchanged, with checkpoint work outside the append transaction; a shift beyond the regression bound is a defect, not a trade.
- **E36-C5 — Golden first (INV-8; spine AD-12):** The baseline record and the golden fixture shall be committed in story 36.0 before any story that uses them, and no later story shall edit them.
- **E36-C6 — Compatibility (INV-10; spine AD-6):** Bundle companions shall sit beside schema v1 files with v1 byte-compatible, `ABI_VERSION` shall stay 1 and `schemas/audit-bundle.schema.json` shall not change; E37 folds the companions into audit schema v2.
- **E36-C7 — Shared files (design shared-file rule):** New code shall go in new modules, and `subcommands.rs`, `transparency_log.rs` and `rotation.rs` shall take dispatch and hooks only; stories 36.2-A, 36.2-B, 36.2-B2 and 36.5 form one lane in that order.
- **E36-C8 — Dormant until installed (INV-5, INV-10; design C-12):** The Host shall issue no head before the scrub hooks, the expiry hooks and the signature object are installed, and every story shall leave a verifiable log.
- **E36-C9 — Decisions are the operator's:** A requirement that follows a recommendation shall say so in its handle, and a different ruling changes that clause, not the structure.

## Story Coverage Matrix

Requirement numbers are `E36-REQ-nn`. Each of the 210 active ids has exactly one story. Story 36.5 also owns the exit requirements (54, 55, 56, 57, 67, 205, 206) because it is the last story to land (see Notes).

| Story | Chunky Vertical Slice | Requirements Covered | Binding Invariants | OKRs Moved |
| --- | --- | --- | --- | --- |
| **36.0** | Baseline record, golden fixture, append-cost spike and the freeze gate, before anything is built | 01, 02, 31, 33, 71, 75, 78, 89, 90, 115, 116, 171, 216 | INV-4, INV-7, INV-8, INV-10 | none tagged |
| **36.1** | The standalone verifier on the fixture, in a clean room | 09, 18, 20, 21, 22, 23, 25, 26, 27, 28, 35, 61, 64, 65, 68, 72, 73, 74, 84, 95, 99, 100, 101, 102, 103, 104, 106, 107, 108, 109, 110, 112, 113, 114, 135, 136, 138, 158, 159, 160, 161, 170, 185, 214, 215 | INV-4, INV-5, INV-6, INV-8, INV-10, E36-INV-1, E36-INV-2 | none tagged |
| **36.2-A** | Dormant evidence infrastructure: tree crate, tables, cycle code, signer trait, one opener | 10, 14, 32, 137, 164, 168, 202 | INV-4, INV-6, INV-7, INV-11 | none tagged |
| **36.2-B** | Scrub hooks: receipts, chain, epoch, sealed protocol and recovery, lock order | 34, 92, 93, 94, 126, 127, 139, 140, 150, 151, 152, 153, 154, 155, 156, 157, 186, 192, 193, 195, 198, 199 | INV-1, INV-4, INV-5, INV-6, INV-11 | none tagged |
| **36.2-B2** | Expiry hooks: state machine, whole-range verification, receipts, durability | 38, 39, 97, 98, 122, 146, 147, 148, 149, 166, 167, 189, 190, 191 | INV-4, INV-5, INV-10 | none tagged |
| **36.2-C** | The signature object: AD-2 type, evidence key, Rust checks, `verify-segments` exit | 08, 62, 63, 70, 111, 162 | INV-4, INV-5, INV-10 | none tagged |
| **36.2-D** | Activation: a running Host signs a head, with signer state, continuity, resume and the paired benchmark | 03, 04, 05, 06, 07, 11, 12, 13, 85, 86, 117, 118, 120, 121, 123, 124, 125, 133, 134, 141, 142, 143, 144, 165, 172, 173, 174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 187, 200, 204, 207, 208, 209, 211, 212, 213 | INV-1, INV-4, INV-5, INV-6, INV-7, INV-9, INV-10 | OKR-2 |
| **36.3** | A real Host run is verified off the Host: export, publication lock, clean-room journey, claim row | 15, 16, 17, 24, 58, 83, 91, 119, 145, 163, 169, 194, 201, 210, 217 | INV-4, INV-5, INV-6, INV-7, INV-10 | OKR-2 |
| **36.4** | This month extends last month: proof from an earlier head, consistency across a lawful scrub | 19, 29, 30, 105 | INV-4, INV-5, INV-6 | none tagged |
| **36.5** | Floor, expiry, status and the upgrade finding; the epic's exit checks on the final tree | 36, 37, 40, 41, 42, 43, 54, 55, 56, 57, 59, 60, 67, 76, 79, 80, 128, 205, 206 | INV-1, INV-5, INV-6, INV-7, INV-9, INV-10, INV-11 | none tagged |
| **36.6** | Replay says which rows were verified | 44, 45, 46, 81, 82, 129, 130, 131, 132, 203 | INV-4, INV-5, INV-6, INV-10 | none tagged |
| **36.7** | SBOM and SLSA provenance per release subject, verified offline | 47, 48, 49, 50, 51, 52, 53, 87, 88 | INV-4, INV-5, INV-6 | none tagged |

## Stories and ids

`tickets.py` accepts only letters and digits in an id, so the hyphen in 36.2-A cannot be kept. Each entry takes the PRD's name with the hyphen dropped: 36.0 is id `0`, 36.1 is id `1`, 36.2-A is id `2A`, 36.2-B2 is id `2B2`, 36.3 is id `3`. The ticket tooling cites a story as `36.<id>`, for example `36.2A`, so a reader finds the PRD's name by reading the tooling's reference; this table is the one mapping.

| Id | PRD and design name | Story | After | Detail |
| --- | --- | --- | --- | --- |
| `0` | 36.0 | The golden fixture and the baseline exist before anything is built | 35.1 | full story file |
| `1` | 36.1 | The auditor verifies the golden sample with a tool that has no MAOS code | 0, 35.1 | full story file |
| `2A` | 36.2-A | Dormant evidence infrastructure | 0, 35.1 | full story file |
| `2B` | 36.2-B | A scrub leaves a signed receipt and never changes the tree | 2A | entry, `refine = true` |
| `2B2` | 36.2-B2 | Expiry verifies against a signed root before it deletes | 2A, 2B | entry, `refine = true` |
| `2C` | 36.2-C | One signature object signs notes, receipts, manifests and the index | 0, 35.1 | full story file |
| `2D` | 36.2-D | A running Host signs a head over its log between rotations | 2A, 2B, 2B2, 2C | entry, `refine = true` |
| `3` | 36.3 | A real Host run is verified on a machine that is not the Host | 1, 2D | entry, `refine = true` |
| `4` | 36.4 | The auditor checks that this month extends last month | 3 | entry, `refine = true` |
| `5` | 36.5 | Erasure, expiry and the retention floor never break the audit | 2B2, 3, 4, 6, 7 | entry, `refine = true` |
| `6` | 36.6 | Replay says which rows were verified | 3 | entry, `refine = true` |
| `7` | 36.7 | A release carries an SBOM and SLSA provenance that verify offline | 35.1 | full story file |

## Operator decisions

The single register of the PRD (OD-1 to OD-15) records the operator's decisions and the remaining open questions. OD-10 is an assumption, not a ruling; no other row is open.

| Id | Decision | Options | Recommendation | Status | Story that holds it | Requirements |
| --- | --- | --- | --- | --- | --- | --- |
| OD-1 | Disk guarantee against mandatory retention | A: a measured bound under stated conditions with an explicit degraded status. B: A plus an additive `audit_max_bytes` key that refuses new Spirit starts at the cap. C: refuse appends at the cap | A; B can follow as an additive key | Decided by the operator, 2026-12-24: A | 36.5 | 40, 59, 76, 128 |
| OD-2 | What "six months or more" means as a floor | A: 180 days. B: 184 days. C: calendar-month arithmetic | B (184 days, which the architecture contract also uses) | Decided by the operator, 2026-12-24: B (184 days) | 36.5 | 36, 37, 43, 60, 79 |
| OD-3 | Default when `audit_keep_days` is unset | A: keep forever, status reads unbounded. B: floor plus a margin. C: one year | A | Decided by the operator, 2026-12-24: A | 36.5 | 41 |
| OD-4 | Upgrade of a Host configured below the new floor | A: refuse to boot, with `preflight --upgrade` naming it first. B: clamp and warn for one release. C: keep the old value | A | Decided by the operator, 2026-12-24: A | 36.5 | 36, 43 |
| OD-5 | `maosctl audit verify-segments` with no key | A: exit non-zero and say signatures were not checked. B: exit zero with a warning. C: exit zero only with an explicit unchecked flag | A | Decided by the operator, 2026-12-23: A | 36.2-C | 63 |
| OD-6 | Host signature policy when the operator sets none | A: Ed25519 and one valid signature. B: the Host refuses to verify until a policy is set | A | Decided by the operator, 2026-12-23: A; `trust-file` writes it and absent Host keys mean it | 36.1; also read by 36.2-C, which owns E36-REQ-70 | 107, 70 |
| OD-7 | SLSA build level | A: offline layer, claimed as Build L1. B: also the hosted attestation, claimed L2 | A in 36.7; B is decided separately and does not block the offline layer | Decided by the operator, 2026-12-23: A; B is a separate later decision | 36.7 | 48 |
| OD-8 | How SBOM and provenance are signed | A: listed in `SHA256SUMS` signed by the release key. B: keyless. C: both | A | Decided by the operator, 2026-12-23: A | 36.7 | 49, 52 |
| OD-9 | Erasure inside the retention floor | A: scrub younger rows with a signed receipt. B: the floor wins and the erasure waits | A | Decided by the operator, 2026-12-23: A | 36.2-B and 36.5 (36.2-B is the first affected story) | 34, 60 |
| OD-10 | The named machine for the baseline and paired runs | A: a named quiet workstation, paired runs each time. B: a dedicated self-hosted runner. C: a shared CI runner, paired runs only | A now, B when one exists | Assumed, not decided: development workstation; operator started 36.0 with this assumption stated, 2026-12-23; changeable by the operator | 36.0 does not wait on it | 01, 03, 04, 05 |
| OD-11 | Which first-party Spirit is the real case | `hello-spirit` or another Spirit from `spirits/` that completes a directed task with no paid call | `hello-spirit` | Decided by the operator, 2026-12-24: `hello-spirit` | 36.3 | 24, 58 |
| OD-12 | Export while an erasure is open | A: refuse with a typed code. B: snapshot and mark the open erasure | A | Decided by the operator, 2026-12-24: A | 36.3 | 17 |
| OD-13 | A live scrub when the evidence key is unavailable | A: proceed unreceipted, the row reads `scrub_unreceipted` (non-pass); a sealed scrub is refused up front. B: refuse the live scrub too | A (Winston) | Decided by the operator, 2026-12-23: A | 36.2-B | 34, 150, 151 |
| OD-14 | Whether the scrub marker row carries a `principal_id` | A: new markers carry the forget intent id instead. B: keep it and disclose it in the export warning | A if 36.2-B's search finds no consumer of the field, else B (Winston) | Decided by the operator, 2026-12-23: A if no consumer is found, else B | 36.2-B | 34, 35 |
| OD-15 | Backfill pace | A: backfill windows start at least 200 ms after the previous one ended, steady 20 ms unchanged, proved on the real implementation in 36.2-D. Alternatives and their cost are in design AD-26 | A (Winston, design v1.5.0) | Decided by the operator, 2026-12-24: A | 36.2-A, 36.2-B, 36.2-B2, 36.2-D | 121, 122 (backfill heads; expiry waits for backfill) |

## Done when

- OKR-2 reads Passable on the epic's final tree: the standalone verifier, run on a machine that is not the Host (no Host files, no MAOS binary, network disabled, only the bundle, the auditor's pinned keys and the verifier), accounts every position to the latest signed head of a real-run bundle of a native Spirit and verifies 100% of the denominator (E36-REQ-24); the Host does not report the share, the verifier computes it from the bundle; the clean-room CI job shows it on every `discipline` run and each release bundle records it (E36-REQ-58).
- Log write latency, throughput and disk growth stay inside the regression bounds against the baseline taken in story 36.0, measured by a paired run on the named machine at the epic's exit (E36-REQ-03, E36-REQ-04, E36-REQ-05).
- The checkpoint encoding ships with the golden fixture and its offline verifier, frozen at exit under the freeze gate, and E37 must keep the fixture passing; the foreign-agent bundle is verified at E40's exit, not here.
- A full `discipline` run on the reviewed revision shows every job passed; a job that was skipped, cancelled or got no runner counts as not passed (E36-REQ-57, E36-REQ-67).
- The failure-mode table holds a row and a named fault-injection test for the checkpoint control and the retention control, the `RELEASE-HOLDS.md` rows carry the freshness, coverage, silent-fork and receipt boundaries, each story's kernel delta is zero or below, and the `network`, `online-adapters` and `air-gap` feature shapes still compile (E36-REQ-13, E36-REQ-54 to E36-REQ-56, E36-REQ-205, E36-REQ-206).
- The release dry run generates and verifies an SBOM and SLSA provenance for every primary subject, the standalone verifier included, and publishes nothing (E36-REQ-53).

## Boundaries

- Outside witness cosignatures, a second signature algorithm, audit schema v2, receipt export, detection of a truncated tail and the I1, I2, I4 witness gaps belong to E37; this epic says freshness is not established and records it as a claim boundary.
- The task store and its backup path belong to E43.
- The foreign-agent bundle is verified at E40's exit; E39 and E40 consume the bundle and the verifier.
- Hosted CI, release publishing and cloud-account evidence are operator approvals, separate from epic status.
- Touch point: E35 story 35.1 (the failure-mode table and the host-configuration shape) — the only E35 need; owner: epic-35-claims-that-hold.
- Touch point: E35 `maos preflight --upgrade` — takes one more finding, `audit_keep_days` below the floor (E36-REQ-43); owner: epic-35-claims-that-hold.
- Touch point: `docs/adr/ADR-072-audit-store-rotation.md` — needs a dated amendment (floor, checkpoint coverage of rotation, scrub and expiry) before story 36.5 closes; owner: operator.
- Touch point: E44 reads the interval and retention host keys; owner: epic-44-assisted-setup.
- Must not change: log before deliver; payloads stay out of the signed log; evidence issued before this epic stays verifiable; the append path.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, sections Requirements (R2), Constraints, Notes
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, sections OKRs (OKR-2), Epic map (E36)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, sections Requirements, Chunky story slice map, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-2, AD-6, AD-8, AD-10, AD-11, AD-12, AD-15)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md (AD-25 to AD-36), sections Story seam contracts (C-1 to C-12), Story map, Story acceptance; machine-readable shapes in contract.yaml beside it

## Notes

- Decision (Sofia, 2026-12-23, slicing): the split is the PRD's chunky story slice map, adopted verbatim: twelve stories (36.0, 36.1, 36.2-A, 36.2-B, 36.2-B2, 36.2-C, 36.2-D, 36.3 to 36.7), with the design's `after` order. The map's heading says "Eight proposed stories" but it lists twelve rows and the design says 36.2 is five stories; the twelve rows stand.
- Decision (Sofia, 2026-12-23, ids): `tickets.py` allows only letters and digits in an id, so a name with a hyphen cannot be one. The ids keep the PRD's names with the hyphen dropped (`0`, `1`, `2A`, `2B`, `2B2`, `2C`, `2D`, `3` to `7`) and the table in Stories and ids maps each to the PRD and design name. From another epic a story is cited as `36.<id>`, for example `36.2D`.
- Decision (Sofia, 2026-12-23, exit owner): the exit requirements (E36-REQ-54, 55, 56, 57, 67, 205, 206) belong to story 36.5, the last story to land. Its `after` is stories 36.2-B2, 36.3, 36.4, 36.6 and 36.7, which with their own prerequisites covers every other story; that is a true prerequisite because the full CI run, the feature-shape build and the final paired benchmark run on the final tree. Stories 36.4, 36.6 and 36.7 otherwise stay parallel after their own prerequisites.
- Decision (Sofia, 2026-12-23, story 36.2-B2 order): the PRD's map lists story 36.2-A only as the prerequisite of 36.2-B2; the design's story map and `lanes` add 36.2-B because both stories change `rotation.rs` and the same tables. The design is the later document (v1.3.1) and wins; 36.2-B2 follows 36.2-A and 36.2-B.
- Decision (Sofia, 2026-12-23, story 36.7 order): story 36.7 follows only 35.1 as the PRD and design say. Its acceptance needs the verifier artifact from story 36.1 because the standalone verifier is a primary release subject; that is recorded in the story, not as an `after`, so the offline layer can start in parallel.
- Decision (Sofia, 2026-12-23, detail): five stories are written in full now (36.0, 36.1, 36.2-A, 36.2-C and 36.7), the ones that can start first. The other seven (36.2-B, 36.2-B2, 36.2-D, 36.3, 36.4, 36.5 and 36.6) stay entries with `refine = true`, because the append-cost spike in story 36.0 can still change their design (its lever is a per-window salt key that gives up per-row shredding); they are refined at pickup, after the spike's result.
- Waits on: no story waits on a decision. The decided rows no longer hold their stories; other dependencies and refinement still apply.
- Decision (operator, 2026-12-24): OD-1 A: a measured bound under stated conditions with an explicit degraded status. OD-2 B: the retention floor is 184 days. OD-3 A: an unset `audit_keep_days` keeps forever and status reads unbounded. OD-4 A: a value below the floor refuses to boot, and `maos preflight --upgrade` names it first. Story 36.5 is released.
- Decision (operator, 2026-12-24): OD-11: the real case for OKR-2 is `hello-spirit`. OD-12 A: export refuses with a typed code while an erasure is open. Story 36.3 is released.
- Decision (operator, 2026-12-24): OD-15 A: backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story. Stories 36.2-A, 36.2-B, 36.2-B2 and 36.2-D are released.
- Assumption (OD-10, 2026-12-23): the operator started story 36.0 with the workstation assumption stated: the baseline and paired runs take place on the development workstation (kernel 7.3.9-2-cachyos when this epic was sliced), and the baseline record names its CPU, disk and kernel. This is an assumption, not a decision; the operator can change the machine. OD-10 does not hold story 36.0.
- Decision (Sofia, 2026-12-23, opener ownership, after independent check TREE-2): E36-REQ-155 and E36-REQ-156 (one opener and its gate) move from story 36.2-A, where the PRD map puts them, to story 36.2-B, where the design places the opener's wiring and `check-log-openers`. A gate that only freezes today's call sites cannot prove that every log and segment connection sets `secure_delete`. Story 36.2-A builds the opener and a temporary gate that permits only the inventoried existing call sites; story 36.2-B migrates every existing call site, removes the exemptions and proves both requirements. The PRD map needs the same ownership change (agent E36PrdJohn is told).
- Decision (Sofia, 2026-12-23, consistency cases): E36-REQ-65 (story 36.1) asks the verifier to return the expected verdict for every fixture case, including the consistency cases, while E36-REQ-29, E36-REQ-30 and E36-REQ-105 are owned by story 36.4. Story 36.1 carries the verifier code the fixture needs and story 36.4 owns the clauses on a real export; neither restates the other.
- Decision (Sofia, 2026-12-23, OD-9 holder, after independent check TREE-1): the design's register lists OD-9 against both 36.2-B and 36.5. Story 36.2-B is the first affected story (it owns E36-REQ-34 and the erasure behaviour); story 36.5 also carries the decision for E36-REQ-60.
- Decision (Sofia, 2026-12-23, spike gate, after independent check S36-3): the append-cost spike in 36.0 has a pass or fail rule: alternating baseline and spike runs in one session, passing only if append P50, P99 and throughput are no worse than the larger of 10% and the baseline's run-to-run spread. A failed spike stops 36.2-A, 36.2-B, 36.2-B2 and 36.2-D until the design is revised and the operator rules; per-window salts are adopted only by that revision.
- Decision (Sofia, 2026-12-23, acceptance wording, after independent check TREE-3): story acceptance does not assume an open decision; decided rows state the operator's ruling.
- Proposed parent changes, not applied: the OKR-2 Passable wording (the four conditions in Done when, under PRD OQ-4), the three spine Contract index rows (evidence bundle companions and the standalone verifier interface, retention and expiry policy, SBOM and SLSA publication), the alignment of the PRD's Checkpoint noun and the spine capability map (`maos-tlog`), the confirmation of spine AD-6 (companions beside v1), and the ADR-072 retention amendment (floor, checkpoint coverage of expiry). This inception edited none of the parent, the spine or ADR-072; each waits for the operator or the architect. The ADR-072 amendment is needed before story 36.5 closes (PRD E36-OQ-7).
- Parked: none. Dropped: E36-REQ-66, E36-REQ-69, E36-REQ-77, E36-REQ-96, E36-REQ-188, E36-REQ-196, E36-REQ-197 (withdrawn in the PRD as duplicates or test form; see its Requirements preamble).
- Assumption: a native Spirit's run on a real Host counts as the real case for OKR-2 at this epic's exit; the PRD's other assumptions are John's guesses, unconfirmed by the operator.
- The design's front matter records two rounds of three independent reviews on its v1.0.0 and v1.1.0 and no review of v1.2.0 or later; Main tested one downgrade behaviour on SQLite 3.46 and nothing else in the design was run.
- Closed 2027-01-01 by the operator, accepted with open items. The [retrospective](epic-36-evidence-core-retrospective.md) records the actions: A4 done; A2 done, its review failed and U1 is fixed in the closing change; A3 and A5 and the other A2 findings are in the backlog (entries 2, 4 and 5); A1 stays partly done (`request_plan_parity_31_4` is unchanged).
