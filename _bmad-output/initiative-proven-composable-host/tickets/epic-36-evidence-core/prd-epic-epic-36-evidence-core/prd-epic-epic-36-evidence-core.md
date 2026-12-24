---
title: "Epic 36: Evidence core"
template: prd-epic
label: "Epic PRD"
version: 1.1.0
status: final
created: "2026-12-23"
updated: "2026-12-23"
sources:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold-retrospective.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - docs/adr/ADR-072-audit-store-rotation.md
  - crates/maos-audit/src/segment.rs
  - crates/maos-bench/benches/iac_throughput_nfr_perf_2.rs
  - tools/verify-audit-bundle/README.md
  - .github/workflows/release.yml
  - .github/workflows/container.yml
  - operator decisions dated 2026-12-18 and 2026-12-19 (initiative Notes)
reviewed: "Standard depth: one combined rubric and fresh-reader pass by the author, headless; no separate reviewer was available"
---

# Epic 36: Evidence core

## Table of Contents

- [Context](#context): the objective, the OKR band this epic reaches, what waits for E37, the settled terms
- [Invariants](#invariants): two local rules on top of the parent's
- [Journeys and flows](#journeys-and-flows): five end-to-end journeys
- [Requirements](#requirements): 210 active EARS clauses (217 ids, 7 withdrawn), grouped by the part of the capability they govern
- [Rules, edge cases and failure modes](#rules-edge-cases-and-failure-modes): what the Host and the verifier do in each odd case
- [Instrumentation](#instrumentation): baseline, regression bounds, how OKR-2 is read
- [Seams](#seams): what this epic takes from and gives to other epics and outside systems
- [Product specifics](#product-specifics): the auditor as a developer-style adopter
- [Changes to the parent](#changes-to-the-parent): deltas recorded for the operator and Sofia
- [Chunky story slice map](#chunky-story-slice-map): eight proposed stories and the coverage matrix
- [Operator decisions](#operator-decisions): options, recommendation and the first story that waits on each
- [Open questions](#open-questions): what the architect and the operator still settle
- [Assumptions](#assumptions): John's guesses with their reasons

## Context

**Parent:** [Proven and Composable Host PRD](../../../prd-proven-composable-host/prd-proven-composable-host.md), section [E36 - Evidence core](../../../prd-proven-composable-host/prd-proven-composable-host.md#e36--evidence-core); the [epic ticket](../epic-36-evidence-core.md) (covers initiative R2); the [architecture spine](../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md).

**Objective.** An auditor verifies a Host's log offline, on a machine that is not the Host, up to a signed head, with no outside party needed.

**Owned capability.** Signed checkpoints, the standalone verifier, the evidence bundle, verification on replay, the retention floor with bounded disk, and SBOM with SLSA provenance. This is E36 in the parent's capability map.

**Key results moved.**

- Evidence a third party can verify (OKR-2 → Passable). Passable is the target and the ceiling of this epic. Good and Excellent wait for E37.
- Counter-metric held: log write latency and disk growth (parent's counter-metrics, OKR-2).

**Binding invariants** (cited by handle and id; text lives in the [parent](../../../prd-proven-composable-host/prd-proven-composable-host.md#invariants)):

- kernel invariants inherited (INV-1), including log before deliver (I2)
- verifiable offline (INV-4)
- fail closed (INV-5)
- no gaps in implementation (INV-6)
- no drift from the objectives (INV-7)
- golden sets first (INV-8)
- kernel envelope (INV-9)
- compatibility (INV-10)
- payloads out of the signed log (INV-11)

Mediated or refused (INV-2) and same governance for foreign agents (INV-3) are not binding here: this epic adds no outbound path and hosts no foreign agent. E37's witness client does.

**Decisions inherited, not re-opened.** Spine AD-1 (kernel ledger), AD-2 (one signature object; E36 delivers the type, Ed25519 and the algorithm policy), AD-8 (checkpoint tables live in the existing log database), AD-10 (checkpoints are tree heads computed off the append path; E36 owns the encoding and the verifier fixture), AD-11 (failure-mode table), AD-15 (additive host keys, absent means closed). Operator decisions of 2026-12-18 and 2026-12-19: E36 needs E35's story 35.1 only; each epic's inception sharpens its bands (PRD OQ-4).

### OKR-2 Passable, made measurable

OKR-2 Passable reads when all four conditions hold on the epic's final tree:

1. **Share.** The standalone verifier accounts for every position from 1 to the tree size of the latest signed checkpoint in the bundle, each as a verified retained row, a covered scrub (E36-REQ-34) or a signed expiry range (E36-REQ-39, E36-REQ-72). Expiry can leave holes anywhere, not only a prefix. The **denominator** is the positions that are not in a signed expiry range. The verifier reports the denominator and the excluded ranges as separate figures (E36-REQ-74), and 100% of the denominator verifies (E36-REQ-24). A position that is none of the three is a coverage gap and fails the run (E36-REQ-73).
2. **Source of the number.** The verifier computes the share from the bundle. The Host does not report it.
3. **Place.** The run happens on a machine that is not the Host (below), on a bundle from a real Host run of a native Spirit.
4. **Counters.** Log write latency and disk growth stay inside the regression bounds against the baseline (Instrumentation).

**What waits for E37, and is not claimed here.** An outside witness cosignature; detection of a truncated tail; a second signature algorithm; audit schema v2; receipt export; the I1, I2, I4 witness gaps. Without a witness, a Host operator can show an auditor an older head with a log cut to match. E36 verifies the log up to the head it is shown, and says so (E36-REQ-28). That limit is a recorded claim boundary (E36-REQ-55).

### Terms made testable

| Term | Testable meaning |
|---|---|
| **A machine that is not the Host** | A verification run where (a) the Host's data root, audit directory, key directory, host configuration and every `maos*` binary are absent, not mounted and not installed; (b) the network is disabled, so any socket attempt fails (a container with `--network=none`); (c) the only inputs are the evidence bundle files, the auditor's pinned public key list handed over outside the bundle, and the verifier. CI runs this in a clean container, with the bundle copied in as an archive (E36-REQ-20). |
| **The project's standalone verifier** | A program in the repository that (a) needs no network, no Host file and no MAOS binary; (b) imports only the Python standard library, enforced by an import allow-list gate, and shares no source code with the Host's checkpoint producer; (c) takes its trust anchor only from the auditor's pinned keys; (d) ships in the release with its own SBOM and SLSA provenance (E36-REQ-20 to E36-REQ-22, E36-REQ-47). |
| **A real Host run of a native Spirit** | A `maos serve` process on a throw-away data root runs a first-party Spirit through a directed task, completes it, and the bundle is exported from that Host. The observable result is a completed native task, no paid provider call recorded in the log, and at least one sealed segment from an actual rotation. No mocked log, no hand-built rows. How the Spirit is kept from paid calls is not a dependency on any E35 story beyond 35.1. |
| **Scrub evidence** | A chain of valid signed scrub receipts that names the frame id with the same payload commitment and the hash of the replacement body (E36-REQ-34, E36-REQ-94, E36-REQ-139). A marker row in the log is never sufficient (E36-REQ-35). |
| **Retention floor** | 184 days, per the recommendation of OD-2 option B, which the architecture contract also uses. |
| **Latest signed checkpoint** | The head with the largest tree size in the bundle. At export the Host first signs a checkpoint over every row committed at that moment (E36-REQ-15), so the verified range has no unsigned tail for rows that existed at export. |
| **Frozen at epic exit** | (1) the checkpoint note text and its signed bytes; (2) the leaf and node hash definitions and their domain separation; (3) the key id derivation and the signature line shape for `Ed25519`; (4) the marker text `not externally witnessed`, which sits outside the signed note body and is derived by the verifier; (5) the verdict vocabulary the fixture uses; (6) the golden fixture's inputs and expected verdicts; (7) the shape of the policy the verifier receives (accepted algorithms and required valid-signature count); (8) the Ed25519 acceptance rules (E36-REQ-115). A change to any of these needs a new version id, a new version that still verifies the previous fixture, and E37's agreement (E36-REQ-33). Not frozen: the checkpoint interval default, the stored tree representation, verifier flags and report layout beyond verdicts and exit status, the bundle container layout until E37's audit v2. |
| **Saved items in scope** | Retention floor of six months or more (value per OD-2) with disk bounded under stated conditions (OD-1) (E36-REQ-36 to E36-REQ-42, E36-REQ-76, E36-REQ-79, E36-REQ-80); SBOM and SLSA provenance on every release artifact, verifiable offline (E36-REQ-47 to E36-REQ-53); verification on replay (E36-REQ-44 to E36-REQ-46). |

**What exists today** (code survey, read-only). Live log rows carry no hash and no per-row signature. Rotation (256 MiB or 30 days) signs segment manifests, and an erasure re-signs a replacement manifest when it re-seals a segment. A missing audit key refuses rotation while the log keeps growing. Segment manifests, audit bundles and trajectory bundles carry one `signature_block` with `algorithm`, `attester_pubkey` and `signature`, not the AD-2 list; they sign the SHA-256 of the canonical unsigned JSON; the Rust verifiers do not test the algorithm string. The existing Merkle tree is a sorted set over frame ids, not an insertion-ordered tree. `maosctl audit verify-segments` can report OK with signatures not checked. `maosctl audit replay` reads a bundle's entries and checks no signature. Forget scrubs and re-seals sealed segments and rewrites live payloads. The expiry floor is 90 days and an unset `audit_keep_days` expires nothing. The release workflow generates no SBOM or SLSA provenance, and the container workflow does not explicitly request either: it delegates the build and cosigns the image digest. The NFR-Perf-2 harness uses an in-memory log and counts frames delivered by the bus, not committed appends. Requirements below state what E36 owns of each.

**Out for this epic** (each owned elsewhere): witness cosignatures, a second signature algorithm, receipt export and the I1, I2, I4 witness gaps (E37); the task store and its backup path (E43); the foreign-agent bundle, verified at E40's exit; hosted CI, release publishing and cloud-account evidence (operator approvals, separate from epic status, spine operational envelope).

## Invariants

Two local rules; the parent's INV-1 to INV-11 bind as listed in Context.

- **E36-INV-1 — Verifier independence:** The standalone verifier shall share no source code with the Host's checkpoint producer.
- **E36-INV-2 — No pass by absence:** IF the standalone verifier cannot read or check a needed input, THEN the standalone verifier shall exit non-zero and verify no row from that input.

## Journeys and flows

The auditor has no name in the parent PRD; Dana is the operator from [UJ-2](../../../prd-proven-composable-host/prd-proven-composable-host.md#journeys).

### E36-UJ-1 — The auditor gets proof of last month and checks it alone

**Moves:** OKR-2 Passable. **Parent journey:** UJ-2 steps one and two.

Dana runs a Host for an audited team. The auditor asks what the team's Spirits did last month.

1. Dana exports an evidence bundle. The Host first signs a checkpoint over every committed row, then writes the bundle: rows, segment manifests, the checkpoint and what the verifier needs to recompute the head (E36-REQ-15, E36-REQ-16).
2. Dana hands the bundle over, with the Host's public audit key on a separate sheet. She does not hand over a Host login, a network route or a MAOS binary.
3. On a laptop with no MAOS and no network, the auditor runs the standalone verifier with the pinned key (E36-REQ-20, E36-REQ-22).
4. The verifier prints per-row verdicts and totals: "412,806 of 412,806 positions up to tree size 412,806 verified; 0 excluded ranges; 0 rows after the head; head signed 2026-12-14T09:12Z; not externally witnessed; freshness not established" (E36-REQ-23, E36-REQ-24, E36-REQ-27, E36-REQ-28, E36-REQ-9).
5. The auditor changes one byte in one segment file and runs it again. The verifier exits non-zero and names the class, "root mismatch" (E36-REQ-25).

**Alternate flows.**

- The Host's audit key is missing at export: the export refuses with a typed code and no bundle is written (E36-REQ-17).
- The auditor supplies the wrong key: the verifier reports an unknown key and verifies nothing (E36-REQ-22, E36-REQ-25).
- The bundle predates this epic (schema v1, no checkpoint): the verifier reports the v1 signature verdict and says no checkpoint exists (E36-REQ-18).

### E36-UJ-2 — The auditor checks that this month extends last month

**Moves:** OKR-2 Passable; shows what Passable cannot show alone. **Parent journey:** UJ-2.

1. The auditor kept last month's checkpoint file. Dana exports this month's bundle with a request for the proof from that checkpoint (E36-REQ-19).
2. The verifier checks that this month's head extends last month's. It reports "consistent: 18,112 rows added since the earlier head" (E36-REQ-29).
3. In a test, a copy of the Host's log has one old row rewritten and its head re-signed. The verifier reports "inconsistent head" (E36-REQ-30).
4. The output still says freshness is not established: only a witness (E37) can show that no newer head was withheld (E36-REQ-28).

### E36-UJ-3 — Routine maintenance does not break the audit

**Moves:** OKR-2 Passable and its disk counter-metric. **Realises** the retention saved item.

1. Dana erases a principal's data under the existing forget path. Frames in sealed segments are scrubbed. The Host signs a scrub receipt in the same transaction as each rewrite (E36-REQ-34, E36-REQ-94).
2. The auditor verifies a fresh bundle. The scrubbed rows show as `scrubbed`, with the scrub receipt, and every other row verifies (E36-REQ-23, E36-REQ-34).
3. In a test, one row is scrubbed in the bundle with no signed receipt. The verifier reports a failure, not `scrubbed` (E36-REQ-35, E36-REQ-95).
4. Dana sets `audit_keep_days` to 365. At the floor plus one day nothing expires. Once an eligible whole sealed segment's newest row is older than 365 days, the Host expires it, but never a segment held by a legal hold or open erasure. A checkpoint covers the expired range first, and the remaining rows still verify, with a hole in the middle if need be (E36-REQ-37, E36-REQ-38, E36-REQ-39, E36-REQ-79, E36-REQ-80, E36-REQ-72).
5. Dana asks for audit status. The Host reports bytes held, the oldest retained row and the floor. Bytes stay inside the published bound under the stated conditions, or the status reads degraded with its cause (E36-REQ-40, E36-REQ-42, E36-REQ-76).
6. A value below the floor, for example 90, is refused at boot, and `maos preflight --upgrade` names it before the switch (E36-REQ-36, E36-REQ-43; OD-4).

### E36-UJ-4 — Replay says which rows were verified

**Moves:** OKR-2 Passable. **Realises** the verification-on-replay saved item.

1. An operator replays an exported bundle's entries to reproduce an incident. `maosctl audit replay` checks the bundle's signature and each entry against its covering checkpoint before it replays the entry (E36-REQ-44).
2. An entry fails inclusion. Replay stops before that entry with a typed code and a non-zero exit (E36-REQ-45).
3. Entries beyond a validated head are marked `unverified_tail` and replay only with the accept flag (E36-REQ-46). A schema v1 bundle with no checkpoint marker is legacy and replays only with the legacy flag (E36-REQ-82).
4. A current-format bundle has had its checkpoint companion removed. Replay rejects it before any entry, flag or no flag, because its signed marker says checkpoint evidence is required (E36-REQ-81, E36-REQ-83).

### E36-UJ-5 — The auditor trusts the build as well as the log

**Moves:** INV-4 for the release; **realises** the SBOM and SLSA saved item.

1. The auditor downloads a release and its `SHA256SUMS`, signature, SBOM and SLSA provenance files.
2. On a machine with no network, the release verification script checks the signature on `SHA256SUMS`, each artifact digest, and that each SBOM and provenance file is listed and bound to its artifact digest (E36-REQ-49, E36-REQ-52).
3. The provenance names source revision and builder. Each SBOM lists its subject's locked build inventory (E36-REQ-47, E36-REQ-48, E36-REQ-51, E36-REQ-87).
4. The standalone verifier from the same release carries its own SBOM and provenance (E36-REQ-47).

```mermaid
flowchart LR
  subgraph Host
    A[Log append] --> B[Committed rows]
    B --> C[Checkpoint: tree head, off the append path]
    C --> D[Signed note, Ed25519]
    B --> E[Sealed segments]
  end
  D --> F[Evidence bundle]
  E --> F
  F -- archive plus pinned key --> G[Auditor machine: no network, no MAOS]
  G --> H[Standalone verifier]
  H --> I[Per-row verdicts, share verified, tail count, freshness not established]
```

*What crosses from the Host to the auditor, and what the auditor needs beside it.*

## Requirements

Ids are stable and never reused. Withdrawn as duplicates: E36-REQ-66 (into 76), E36-REQ-69 (into 107), E36-REQ-77 (into 29), E36-REQ-96 (into 35). Withdrawn as test form, left to the architecture's story acceptance table: E36-REQ-188 (its claim moves into 205) and E36-REQ-196 (deadlock avoidance under E36-REQ-192) and E36-REQ-197 (stale `.partial` cleanup, covered by the acceptance line on private `.partial` files). Each clause names one response. Subjects use the parent's nouns. The invariants each clause binds are in the [coverage matrix](#chunky-story-slice-map).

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

## Rules, edge cases and failure modes

Behaviour that builders must enforce is promoted to a requirement; this table names the case and points to it.

| Case | What the product does | Requirement |
|---|---|---|
| Audit key missing at checkpoint time | Appends continue; a checkpoint-failed row is written; export is refused until a checkpoint can be signed | E36-REQ-12, E36-REQ-17 |
| Crash after a row commits and before the next checkpoint | The row sits in the unsigned tail. The next checkpoint covers it. Verifiers count the tail apart | E36-REQ-06, E36-REQ-27 |
| Crash during a checkpoint write | A partial checkpoint is never visible; the previous head stays the latest | E36-REQ-85 |
| Disk full or other failed checkpoint write | Appends fail closed as today; no head beyond the last committed checkpoint is advertised | E36-REQ-86 |
| Log is empty at export | No checkpoint exists, so the export is refused | E36-REQ-17 |
| Rows commit while an export runs | Rows after export start fall outside the bundle; the bundle has no unsigned tail | E36-REQ-15 |
| Export during rotation or an open erasure | The Host takes one consistent snapshot, or refuses with a typed code while an erasure is open | E36-REQ-15, E36-REQ-17 |
| Rows written before this epic | The first checkpoint covers them. They were unsigned until rotation, so a checkpoint attests the log as held at signing time | E36-REQ-55 |
| Older head shown with a log cut to match | Not detectable without a witness; the verifier states freshness is not established | E36-REQ-28, E36-REQ-55 |
| Wrong or unknown key | Verifier reports the key class and verifies no row | E36-REQ-22, E36-REQ-25 |
| Bundle file missing, truncated or unparsable | Verifier exits non-zero and verifies nothing from that input | E36-INV-2 |
| Verifier machine clock is wrong | No verdict depends on the verifier's clock | E36-REQ-20 |
| Expiry would cut inside the floor | Expiry removes nothing | E36-REQ-37 |
| Expiry of a segment under legal hold or open erasure | The segment stays and audit status reads degraded with the cause | E36-REQ-80, E36-REQ-76 |
| Expired segment between two retained ones | The verifier lists the signed range as excluded and verifies both neighbours | E36-REQ-72, E36-REQ-74, E36-REQ-75 |
| A position that is neither retained, scrubbed nor in a signed expiry range | Coverage gap; non-zero exit | E36-REQ-73 |
| Lawful scrub after the auditor saved a head | A fresh head still extends the saved head; an unrelated change to the row fails | E36-REQ-29, E36-REQ-78 |
| Current-format bundle with its checkpoint files removed | Verifier and replay reject it; it is not a legacy bundle or a tail | E36-REQ-81, E36-REQ-84 |
| Fewer valid signatures than the required count | Checkpoint refused | E36-REQ-68, E36-REQ-71 |
| Release dry run | Evidence for every primary subject generated and checked; nothing published | E36-REQ-53, E36-REQ-88 |

```mermaid
stateDiagram-v2
  [*] --> committed: row appended
  committed --> covered: signed checkpoint covers the row
  covered --> sealed: rotation moves the row into a segment
  covered --> scrubbed: erasure, with a signed scrub receipt
  sealed --> scrubbed: erasure reseals the segment
  sealed --> expired: whole segment older than the floor and keep_days
  expired --> [*]
```

*A row's evidence states. A row is an unsigned tail until the next checkpoint covers it. An expired row leaves the verified count, and the verifier lists the expired range.*

## Instrumentation

### The baseline, taken before the first story

| Item | Decision |
|---|---|
| **Workload** | The NFR-Perf-2 harness (`iac_throughput_nfr_perf_2`) as a start: 4 producers, `TaskAssign` frames of fixed redacted payload size, the real bus adapter. It uses an in-memory log today, so the baseline switches it to the real file-backed WAL SQLite log writer, which disk growth needs. A per-append latency histogram is added. The counter changes too: today it counts frames delivered after the bus, not commits, so the baseline counts an append after its database commit (E36-REQ-90). Delivered frames per second stays as its own recorded metric. A run appends at least 100,000 rows |
| **Method** | Release profile. Five runs on one quiet named machine. Median and run-to-run spread recorded for append P50 and P99 latency, committed appends per second and delivered frames per second. After the run: live bytes per row (pages used, minus the free list, as ADR-072 counts), bytes per row after a forced rotation, and segment manifest bytes |
| **Record** | A committed file: harness revision, commit hash, machine description, toolchain, command lines, all five results, and a formula for total audit bytes at a given row rate, retention and rotation setting (the disk bound) |
| **Comparison** | A paired run in the same session: the baseline commit and the candidate commit, alternating, on the same machine. Stored absolute numbers inform; the pair decides, because shared CI runners vary |
| **Taken** | In story 36.0, before any other story starts (E36-REQ-01). The same operation is measured on the baseline and the candidate revision (E36-REQ-90) |

### Regression bounds

| Measure | Bound |
|---|---|
| Append P50 and P99, throughput | Not worse than the larger of 10% and the baseline's own run-to-run spread, with checkpoints at the default interval, including during a checkpoint computation |
| Audit bytes per row | Not above baseline by more than 10%, checkpoint data included |
| Disk with `audit_keep_days` set | At or under the formula in the baseline record when nothing prevents expiry (E36-REQ-40, OD-1). Otherwise audit status reads degraded with the cause (E36-REQ-76). No unconditional bound is claimed: legal holds, open erasures and a missing audit key stop expiry or rotation |

The append path is unchanged by design (spine AD-10). Any shift beyond noise means checkpoint work reached the hot path, which is a defect, not a trade.

### OKR-2 readings

| Measure | Instrument | Read | By |
|---|---|---|---|
| **OKR-2 Passable**: share verified to the head (E36-REQ-24) | The clean-room CI job: a hermetic real-run journey exports a bundle; the verifier in a `--network=none` container with no MAOS prints the share | On every `discipline` run of the branch; recorded again at each release bundle (E36-REQ-58) | Operator, at the release bundle |
| **Counter**: append latency and throughput (E36-REQ-03, E36-REQ-04) | Paired benchmark run against the baseline | Once per story that touches the append path or checkpoint scheduling; once at epic exit | Dev; operator reads the exit run |
| **Counter**: disk growth (E36-REQ-05, E36-REQ-40) | Bytes per row and simulated-clock disk test | Same as above | Dev |
| **Frozen encoding holds** (E36-REQ-33) | Fixture digest check in `discipline` | Every run | CI |
| **Release evidence** (E36-REQ-49, E36-REQ-52) | Dry-run release job | Every `discipline` run that runs the dry-run path, and at each release | Operator |

## Seams

| Other side | This epic needs or offers | Owner | If unavailable |
|---|---|---|---|
| E35 story 35.1 | Needs the failure-mode table and the host-configuration shape (the only E35 need, decision 2026-12-19) | E35, built | Not blocking; both shipped on the branch |
| E35 `preflight --upgrade` | Offers one more finding, `audit_keep_days` below the floor (E36-REQ-43) | E35's report code | Without it the refusal shows at boot only |
| E37 | Offers the signature list type, the policy enforcement, the checkpoint encoding and the fixture. E37 must verify the fixture unchanged (spine AD-10) | E37 | Not applicable; E37 waits on E36 |
| E39, E40 | Offer the evidence bundle and the verifier. E39 waits on the bundle. The foreign-agent bundle is verified at E40's exit | E39, E40 | Their stories wait |
| E41 | Offers the signature list type for skill manifests (spine AD-2) | E41 | E41 waits |
| E43 | Offers the checkpoint model inputs. E43's task store and its backup are out. E36 does not use E43's store helper (spine AD-8) | E43 | None; independent |
| E44 | Offers host keys for interval and retention (additive, AD-15) | E44 | Defaults apply |
| ADR-072 (audit rotation) | Amends the 90-day expiry floor to the floor OD-2 settles and adds checkpoint coverage of rotation, scrub and expiry | Operator | Rulings on OD-1 to OD-4 needed before 36.5; OD-9 decided 2026-12-23 |
| The auditor's machine | Receives bundle files, the pinned key list and the verifier by any carrier. Sends nothing | The auditor | Not applicable: no dependency on a reachable system |
| Release pipeline | Hosted CI and signing secrets. Dry run proves SBOM and provenance generation. Publishing is an operator approval (spine operational envelope) | Operator | Dry-run result stands as the evidence; publishing waits |
| Audit key custody | The operator audit seed signs checkpoints as it signs segment manifests (ADR-072 decision 3) | Operator | Checkpoint refused, appends continue (E36-REQ-12) |

**Public surface.** The frozen items in Context. Everything else may change in a minor release; a frozen item changes only under a new version id with dual-read (E36-REQ-33). No service objective applies: nothing here is a service.

```mermaid
sequenceDiagram
  participant Dana as Operator
  participant Host
  participant Aud as Auditor machine
  Dana->>Host: export evidence bundle (optional: earlier checkpoint)
  Host->>Host: sign checkpoint over all committed rows
  Host-->>Dana: bundle files
  Dana->>Aud: bundle archive, with the pinned key on a separate channel
  Aud->>Aud: run standalone verifier, no network
  Aud-->>Dana: verdicts, share verified, freshness not established
```

*The export and the offline check. Nothing returns to the Host.*

## Product specifics

### The auditor adopts a tool

The auditor is the adopter. They arrive with a bundle and a question, not with MAOS knowledge.

- **Onboarding.** One page in the repository's docs, written for a person with no MAOS install: what to receive from the operator (bundle, pinned key), the one command, how to read the output. The page states the freshness limit in plain words.
- **Errors.** Each failure prints the class, one line of cause and which input it concerns. No payload text and no key material appear in an error (spine consistency convention, Errors).
- **Samples.** The frozen fixture doubles as a sample: one passing set and the tamper cases, each with the expected output.
- **Documentation.** The verdict vocabulary is listed in the page. E37 adds the witness vocabulary to it.

## Changes to the parent

Headless run: the parent files are not edited. Deltas for the operator and Sofia:

| Item | Change | Impact |
|---|---|---|
| **OKR-2 Passable row** | Replace "100% up to the latest checkpoint, with the project's standalone verifier" with the four conditions in Context, under PRD OQ-4. The parent's wording stays valid; this is the sharpened form | Operator confirms. Sofia syncs the epic ticket's Done when |
| **Spine Contract index** | Add rows: (1) evidence bundle companions and the standalone verifier interface, owner E36, consumed by E37, E39, E40; (2) retention and expiry policy; (3) SBOM and SLSA publication in the release | Architect. E37 and E39 consume row 1 |
| **Spine capability map and PRD noun table** | The PRD's Checkpoint noun names `maos-audit` as record holder; the spine's capability map puts the tree and note in the new `maos-tlog`. Align the PRD wording | Architect |
| **ADR-072** | The 90-day floor for `audit_keep_days` becomes the floor OD-2 settles; segment expiry gains checkpoint coverage. Needs a dated amendment (spine: one ADR per decision, numbered after ADR-078 now that E35 used 074 to 078) | Operator (OD-2) |
| **Spine AD-6** | AD-6 puts audit schema v2 in E37. This epic ships bundle companions beside v1 files, so v1 stays byte-compatible. E37 folds them into v2 | None if the architect confirms (E36-OQ-3) |
| **Initiative Notes** | None. The 2026-12-18 and 2026-12-19 decisions hold as written | None |
| **Parent touch point ADR-069** | Not triggered: forecast kernel delta is zero in every story (spine capability map locates E36 outside the kernel) | None |

## Chunky story slice map

Eight proposed stories. Each ends in something a person can run and check in one sitting. None is a layer ticket. Sofia assigns the final numbers and `after` refs.

**Why 36.0 is a story and not a note inside 36.1.** Spine AD-12 and initiative constraint C8 say the golden set's commit precedes the first story of the epic, and an `xtask` check compares commit order. A commit inside 36.1 would not precede 36.2 or 36.7 if they run in parallel, and inputs written while the verifier is built can be chosen to match it. A small first story gives Sofia a unit to slice, review and accept, gives the commit-order check a boundary (E36-REQ-89), and puts the baseline (E36-REQ-01) in the same place. It is a precondition, not a layer: a person re-runs the baseline on the named machine and sees the record reproduce, and sees the fixture manifest check pass and a planted edit to one input byte fail. The leaf contract that Winston is choosing in the epic's technical design must be fixed first, because the golden bytes depend on it (E36-OQ-1). An independent generator, not the Host's producer, writes the bytes.

| Story | Outcome | Journey beats | After |
|---|---|---|---|
| **36.0 — The golden fixture and the baseline exist before anything is built** | The baseline record (file-backed harness, committed-append counter, named machine) and the golden fixture (input bytes from an independent generator, expected verdicts for every case including tamper, threshold, coverage, scrub-consistency and legacy cases, and a manifest) are committed. The append-cost spike runs a file-backed harness with a synthetic checkpoint cycle writing salt rows, paired against the baseline revision, so a failing design is found before 36.2. The commit-order gate fails a later edit | Precondition for every beat | 35.1 (declared need; uses nothing from it) |
| **36.1 — The auditor verifies the golden sample with a tool that has no MAOS code** | The standalone verifier, written against the committed fixture and not allowed to change it, prints the expected verdict for every case in a no-network container with no MAOS. It applies the signature policy and threshold, accounts every position, and reads a schema v1 block as a one-element list. A planted import outside the standard-library allow-list fails the gate | UJ-1 beats 3 to 5 on the sample; UJ-2 beat 3 on the fixture | 36.0 (and 35.1) |
| **36.2-A — Dormant evidence infrastructure** | The tree crate, tables, the connection opener with `secure_delete` and a temporary gate that freezes today's call sites, and the leaf-count head size exist, with nothing wired: no head is signed, no row is leafed, and the append path is untouched | None (infrastructure) | 36.0 (and 35.1) |
| **36.2-B — Scrub hooks** | Every existing call site migrates to the one opener, the exemptions are removed and the permanent gate is proved (E36-REQ-155, E36-REQ-156). Scrubs and recovery follow one lock order. An erasure signs chained scrub receipts, records the commitment once, shreds the salt and never changes the tree. A live scrub with no key proceeds unreceipted. A sealed scrub is refused up front without the key, keeps a durable record and resumes by phase at boot | UJ-3 beats 1 to 3, producer side | 36.2-A |
| **36.2-B2 — Expiry hooks** | An expiry runs one durable authorising transaction that re-reads holds, verifies every leaf, archives the manifest, stores proof material, signs an expiry receipt, releases the sealed ids, stops on a new hold, and checks `synchronous` is FULL before it unlinks | UJ-3 beat 4, producer side | 36.2-A |
| **36.2-C — The signature object** | The AD-2 signature list type, the derived evidence key, the Rust verifier algorithm checks and the `verify-segments` exit land, and the Rust loader rejects bad keys | None (contract) | 36.0 (and 35.1) |
| **36.2-D — A running Host signs a head over its log between rotations** | A real `maos serve` emits signed checkpoints in the frozen encoding at the configured interval, reproducing the fixture's bytes. Rows across rotation form one sequence. A missing key does not stop appends. An interrupted or failed write leaves the previous head. It activates the cycle, backfill, signing, the writer interlock, the signer file and its continuity checks, resume, key rotation and the degraded statuses only once the hooks and the signature object are installed. The failure-mode rows exist. Paired benchmark shows the append path inside its bounds | UJ-1 beat 1 (checkpoint half) | 36.2-A, 36.2-B, 36.2-B2, 36.2-C |
| **36.3 — A real Host run is verified on a machine that is not the Host** | A native Spirit completes a task on a real Host with no paid call recorded, the log rotates, the operator exports, and the bundle verifies at 100% of the denominator in a clean container with no network. This is the OKR-2 Passable witness. Schema v1 bundles report a non-pass status. The bundle carries a signed marker, and removing its checkpoint files fails. The export refuses without a head | UJ-1 beats 1 to 5, all alternate flows | 36.1, 36.2-D |
| **36.4 — The auditor checks that this month extends last month** | Export with an earlier checkpoint includes the proof. The verifier confirms extension, reports a rewritten history, and still confirms extension after a lawful scrub. The freshness limit is printed and recorded as a claim boundary | UJ-2 | 36.3 |
| **36.5 — Erasure, expiry and the retention floor never break the audit** | Scrub records and expired ranges are covered. Erasure still works inside the floor. In a simulated-clock test: nothing expires at the floor plus one day under a 365-day setting, an eligible whole segment expires after 365 days, and a held segment stays on the same clock. A hole in the middle still verifies. A value below the floor is refused at boot and named by `preflight --upgrade`. Audit status reports the figures and reads degraded with its cause when a hold, an open erasure or a missing key stops expiry or rotation | UJ-3 | 36.2-B2, 36.3 |
| **36.6 — Replay says which rows were verified** | `maosctl audit replay` checks the bundle signature and each entry against its checkpoint, stops on a failure, labels tail entries, takes legacy bundles only with the legacy flag, and rejects a current-format bundle whose evidence is missing even with the tail flag | UJ-4 | 36.3 |
| **36.7 — A release carries an SBOM and SLSA provenance that verify offline** | A committed subject inventory names each primary subject and evidence companion. The release dry run generates an SBOM and provenance for each primary subject, including the verifier, and fails on an empty inventory or a missing subject. The signed `SHA256SUMS` lists them. The release script verifies them with no network. A planted mismatch fails the release job | UJ-5 | 35.1; acceptance needs 36.1's verifier |

**Order and parallel lanes.** The only E35 prerequisite is 35.1 (decision 2026-12-19). 36.0 comes first inside the epic and declares it. 36.1, 36.2-A and 36.2-C follow 36.0. 36.2-B and 36.2-B2 follow 36.2-A. 36.2-D follows A, B, B2 and C: it is the activation, and the Host leafs and signs nothing before the hooks and the signature object exist. 36.3 follows 36.1 and 36.2-D. 36.4 and 36.6 follow 36.3. 36.5 follows 36.2-B2 and 36.3. 36.7 follows 35.1 and can start in parallel, but its acceptance needs the real verifier from 36.1. The last story to land runs the exit checks (E36-REQ-56, E36-REQ-57) and the final paired benchmark. [INFERENCE] 36.2-A, 36.2-B, 36.2-B2 and 36.5 all touch the log adapter and rotation code and need a lane order, as Epic 35 settled for its shared files.

**Kernel ledger.** Forecast zero in every story. A story that measures above zero brings its own net to zero or below in the same story by re-homing or removing kernel production code (spine AD-1; compaction in place does not count; E36-REQ-54).

### 100% requirement coverage

Each active requirement has exactly one owning story. Sub-stories 36.2-A, 36.2-B and 36.2-C are the owners of the 36.2 requirements. "Exit" means the last story of the epic to land, which runs the exit checks. A story that needs a requirement it does not own consumes it as a test input and does not restate it.

**Owned by story.**

| Story | Requirements owned |
|---|---|
| 36.0 | 01, 02, 31, 33, 71, 75, 78, 89, 90, 115, 116, 171, 216 |
| 36.1 | 09, 18, 20, 21, 22, 23, 25, 26, 27, 28, 35, 61, 64, 65, 68, 72, 73, 74, 84, 95, 99, 100, 101, 102, 103, 104, 106, 107, 108, 109, 110, 112, 113, 114, 135, 136, 138, 158, 159, 160, 161, 170, 185, 214, 215, and E36-INV-1, E36-INV-2 |
| 36.2-A | 10, 14, 32, 137, 164, 168, 202 |
| 36.2-B | 34, 92, 93, 94, 126, 127, 139, 140, 150, 151, 152, 153, 154, 155, 156, 157, 186, 192, 193, 195, 198, 199 |
| 36.2-B2 | 38, 39, 97, 98, 122, 146, 147, 148, 149, 166, 167, 189, 190, 191 |
| 36.2-C | 08, 62, 63, 70, 111, 162 |
| 36.2-D | 03, 04, 05, 06, 07, 11, 12, 13, 85, 86, 117, 118, 120, 121, 123, 124, 125, 133, 134, 141, 142, 143, 144, 165, 172, 173, 174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 187, 200, 204, 207, 208, 209, 211, 212, 213 |
| 36.3 | 15, 16, 17, 24, 58, 83, 91, 119, 145, 163, 169, 194, 201, 210, 217 |
| 36.4 | 19, 29, 30, 105 |
| 36.5 | 36, 37, 40, 41, 42, 43, 59, 60, 76, 79, 80, 128 |
| 36.6 | 44, 45, 46, 81, 82, 129, 130, 131, 132, 203 |
| 36.7 | 47, 48, 49, 50, 51, 52, 53, 87, 88 |
| Exit | 54, 55, 56, 57, 67, 205, 206 |

(Numbers are `E36-REQ-nn`.) The count is 210 active ids across the rows, none twice.

**Invariants bound, per requirement.** The owner of each requirement is in the table above.

| Requirement | Invariants bound |
|---|---|
| 01 Baseline record first | INV-7 |
| 02 Golden fixture first | INV-8 |
| 03 (OKR-2) Append latency held | INV-1 (I2), INV-9 |
| 04 (OKR-2) Append throughput held | INV-1 (I2) |
| 05 (OKR-2) Disk growth held | INV-7 |
| 06 Signed head between rotations | INV-4 |
| 07 Off the append path | INV-1 (I2) |
| 08 Signature list | INV-4 |
| 09 Witness marker | INV-5 |
| 10 One sequence across rotation | INV-4 |
| 11 Interval setting | INV-5 |
| 12 Key unavailable | INV-5 |
| 13 Failure-mode rows | INV-5, INV-6 |
| 14 No payload in a checkpoint | INV-11 |
| 15 Cover before export | INV-4 |
| 16 Bundle contents | INV-4, INV-10 |
| 17 No bundle without a head | INV-5 |
| 18 Older bundles verify | INV-10 |
| 19 Proof from an earlier head | INV-4 |
| 20 Clean-room run | INV-4 |
| 21 Independence gate | INV-4, INV-6 |
| 22 Pinned trust only | INV-4, INV-5 |
| 23 Per-row verdicts | INV-4 |
| 24 (OKR-2) Hundred percent to the head | INV-4, INV-6 |
| 25 Distinct failure classes | INV-5 |
| 26 Algorithm policy | INV-4, INV-5 |
| 27 Tail counted apart | INV-6 |
| 28 Freshness stated | INV-6 |
| 29 Consistency check | INV-4 |
| 30 Inconsistency reported | INV-5 |
| 31 Fixture content | INV-4, INV-8 |
| 32 Producer and verifier agree | INV-6 |
| 33 Freeze gate | INV-10 |
| 34 Scrub is receipted | INV-1, INV-4, INV-11 |
| 35 Unreceipted scrub fails | INV-5 |
| 36 Floor at boot | INV-5 |
| 37 Floor at expiry | INV-5, INV-10 |
| 38 Verifiable after expiry | INV-4, INV-10 |
| 39 Expiry is covered | INV-4 |
| 40 Disk bound under conditions | INV-7 |
| 41 Unset means keep | INV-5, INV-10 |
| 42 Audit status | INV-6 |
| 43 Upgrade report | INV-5 |
| 44 Check before replay | INV-4 |
| 45 Stop on failure | INV-5 |
| 46 Tail entries | INV-5, INV-6 |
| 47 SBOM per subject | INV-4, INV-6 |
| 48 Provenance per subject | INV-4, INV-6 |
| 49 Signed | INV-4 |
| 50 Mismatch stops the release | INV-5 |
| 51 SBOM matches the build inventory | INV-6 |
| 52 Offline verification | INV-4 |
| 53 Rehearsal without publishing | INV-6 |
| 54 Kernel ledger | INV-9 |
| 55 Claim rows | INV-6 |
| 56 Feature shapes compile | INV-1, INV-10 |
| 57 Full CI before built | INV-6 |
| 58 (OKR-2) Read per release | INV-4, INV-7 |
| 59 Missing key and disk | INV-5 |
| 60 Erasure inside the floor | INV-1, INV-11 |
| 61 Schema v1 block as a list | INV-4, INV-10 |
| 62 Rust verifiers check the algorithm | INV-4, INV-5, INV-10 |
| 63 No key, no pass | INV-5 |
| 64 Totals | INV-4 |
| 65 Verifier meets the fixture | INV-4, INV-8 |
| 67 No runner is not green | INV-6 |
| 68 Signature threshold | INV-4, INV-5 |
| 70 Host applies the policy | INV-4, INV-5 |
| 71 Threshold case | INV-8 |
| 72 Every position accounted | INV-4, INV-6 |
| 73 Coverage gap fails | INV-5 |
| 74 Two shares | INV-6 |
| 75 Coverage cases | INV-8 |
| 76 Degraded retention shown | INV-5, INV-6 |
| 78 Scrub consistency case | INV-8 |
| 79 Expiry at the configured age | INV-6 |
| 80 Holds keep segments | INV-1, INV-5 |
| 81 Missing evidence is not a tail | INV-5 |
| 82 Legacy bundles | INV-5, INV-10 |
| 83 Signed marker | INV-4, INV-5 |
| 84 Marker is enforced | INV-5 |
| 85 Interrupted write | INV-5 |
| 86 Failed write | INV-5 |
| 87 Subject inventory | INV-6 |
| 88 Empty inventory fails | INV-5, INV-6 |
| 89 Golden freeze gate | INV-8 |
| 90 Count commits | INV-7 |
| 91 Marker in the index | INV-5 |
| 92 Leaf salt shredded | INV-1, INV-11 |
| 93 Scrub leaves the tree alone | INV-1, INV-4 |
| 94 Scrub receipt content | INV-1, INV-4, INV-11 |
| 95 Failure names | INV-5 |
| 97 Expiry receipt content | INV-4, INV-10 |
| 98 Evidence survives expiry | INV-4, INV-10 |
| 99 Ranges need receipts | INV-4, INV-6 |
| 100 Backfill gaps need one receipt | INV-4, INV-6 |
| 101 Empty head fails | INV-5, INV-6 |
| 102 Principal printed | INV-6 |
| 103 Backfill boundary printed | INV-6 |
| 104 Unchecked consistency printed | INV-6 |
| 105 Only the auditor's head counts | INV-4, INV-6 |
| 106 Trust outside the bundle | INV-4, INV-5 |
| 107 No verifier default | INV-5 |
| 108 Keys pinned per use | INV-4 |
| 109 Bad keys rejected | INV-5 |
| 110 Distinct keys counted | INV-4 |
| 111 Evidence key | INV-4, INV-5 |
| 112 Input limits | INV-5 |
| 113 Strict parsing | INV-5 |
| 114 No exception passes | INV-5, INV-6 |
| 115 Ed25519 rules | INV-4 |
| 116 One vector file | INV-4, INV-8 |
| 117 Epoch bumped | INV-1, INV-4 |
| 118 Windows commit on a steady epoch | INV-1, INV-4 |
| 119 Export discarded after a change | INV-4, INV-5 |
| 120 Target id | INV-4 |
| 121 Backfill heads | INV-4 |
| 122 Expiry waits for backfill | INV-5 |
| 123 Unaware writers fail closed | INV-5, INV-10 |
| 124 Downgrade detected, not prevented | INV-10 |
| 125 Old restore is visible | INV-6 |
| 126 Secure scrub | INV-1, INV-11 |
| 127 Erasure claim bounded | INV-6, INV-11 |
| 128 Bounded only when clear | INV-6 |
| 129 Erased rows | INV-4, INV-6 |
| 130 Strict run | INV-5 |
| 131 Tail accepted | INV-5 |
| 132 Legacy accepted | INV-5, INV-10 |
| 133 Dormant until installed | INV-5, INV-10 |
| 134 Prior means survive | INV-10 |
| 135 Verifier exit codes | INV-5, INV-6 |
| 136 No verified rows | INV-5, INV-6 |
| 137 Size is the leaf count | INV-4 |
| 138 Held at backfill | INV-6 |
| 139 Receipt chain | INV-4 |
| 140 Commitment recorded once | INV-4, INV-11 |
| 141 Signer state outside the log | INV-4, INV-5 |
| 142 Heads only extend | INV-4 |
| 143 No second backfill | INV-5 |
| 144 New origin is explicit | INV-5 |
| 145 Publication lock | INV-4 |
| 146 Leaves checked before unlink | INV-4, INV-5 |
| 147 Proof material kept | INV-4 |
| 148 Manifest archived | INV-4, INV-10 |
| 149 A new hold stops expiry | INV-5 |
| 150 Sealed scrub needs the key | INV-5 |
| 151 Live scrub proceeds | INV-1, INV-6 |
| 152 Durable scrub record | INV-5 |
| 153 Only overlapping windows wait | INV-1 |
| 154 Boot recovery | INV-5 |
| 155 One opener | INV-1, INV-11 |
| 156 Opener gate | INV-6 |
| 157 Pending WAL truncate | INV-6 |
| 158 Limits shown | INV-6 |
| 159 Strict trust file | INV-5 |
| 160 Receipt signatures | INV-4 |
| 161 Key validity range | INV-4 |
| 162 Rust loader limits | INV-5 |
| 163 Envelope files | INV-4 |
| 164 Rotation trigger | INV-7 |
| 165 Cycle lock | INV-5 |
| 166 Synchronous check | INV-5 |
| 167 Sealed ids released | INV-4 |
| 168 REAL leaf encoding | INV-4 |
| 169 REAL in the bundle | INV-4 |
| 170 Bare floats refused | INV-5 |
| 171 REAL fixture case | INV-8 |
| 172 Signer file contents | INV-4, INV-5 |
| 173 Same transaction | INV-4 |
| 174 Signer ahead is a break | INV-5 |
| 175 Missing state is a break | INV-5 |
| 176 Database ahead | INV-4 |
| 177 Idempotent re-sign | INV-4 |
| 178 Stored salts reused | INV-4 |
| 179 Segment files checked | INV-5, INV-6 |
| 180 Segment status keeps continuity | INV-6 |
| 181 Pending operation first | INV-5 |
| 182 Resume | INV-4, INV-5 |
| 183 Seed change | INV-4, INV-10 |
| 184 Retired keys in the trust file | INV-4 |
| 185 Where the bound is checked | INV-4 |
| 186 Receipt size | INV-4 |
| 187 Backup order | INV-6 |
| 189 Authorising transaction | INV-5 |
| 190 Late hold | INV-5 |
| 191 No unlink without an archive | INV-5 |
| 192 One lock order | INV-5 |
| 193 Scrub locks first | INV-5 |
| 194 Exporter locks last | INV-5 |
| 195 Recovery locks first | INV-5 |
| 198 Operation record | INV-5 |
| 199 Recovery checks hashes | INV-4, INV-5 |
| 200 Pending stops heads | INV-4, INV-5 |
| 201 Export refuses while pending | INV-5 |
| 202 Raw commitment bytes | INV-4 |
| 203 Held at backfill in replay | INV-4, INV-6 |
| 204 Degraded statuses | INV-6 |
| 205 Silent fork recorded | INV-6 |
| 206 Receipt attests the act | INV-6 |
| 207 First activation | INV-5 |
| 208 Bootstrap continues | INV-5 |
| 209 Resume receipt | INV-4, INV-5 |
| 210 Resume receipt shipped | INV-4 |
| 211 Abandoned set | INV-5 |
| 212 No proof from abandoned heads | INV-5 |
| 213 Resume below the latest head | INV-5 |
| 214 Resume shown | INV-6 |
| 215 Other exit codes | INV-5 |
| 216 Resume fixtures | INV-8 |
| 217 Resume claim | INV-6 |
| E36-INV-1 Verifier independence | INV-4 |
| E36-INV-2 No pass by absence | INV-5 |

**Coverage check.** The active ids E36-REQ-01 to E36-REQ-217, less the seven withdrawn, each appear once with one owner. The five `(OKR-2)` clauses (03, 04, 05, 24, 58) each have an owner. Each binding parent invariant is bound by at least one row: INV-1 (03, 07, 34, 56, 60), INV-4 (the verifier and receipt rows), INV-5, INV-6, INV-7 (01, 05, 40, 58, 90), INV-8 (02, 31, 71, 75, 78, 89, 116), INV-9 (03, 54), INV-10 (16, 18, 33, 37), INV-11 (14, 34, 60, 92, 127). Uncovered: none.

## Operator decisions

Each row gives the options, recommendation and affected story. No row is Open (OD-15, backfill pace, was decided 2026-12-24). OD-10 remains an assumption, not a ruling: the operator started story 36.0 on 2026-12-23 with the development workstation assumption stated and may change it.
 
Decided by the operator, 2026-12-23: OD-5 A (no key: non-zero exit and signatures not checked); OD-6 A (Ed25519 and one valid signature, written by `trust-file` and used when Host keys are absent); OD-7 A (offline SLSA Build L1; hosted attestation and L2 are a separate later decision); OD-8 A (SBOM and provenance listed in `SHA256SUMS` signed by the release key); OD-9 A (erasure overrides the retention floor with a signed scrub receipt); OD-13 A (a keyless live scrub proceeds unreceipted with non-pass `scrub_unreceipted`, while a keyless sealed scrub is refused up front); OD-14 A if 36.2-B's search finds no consumer of `principal_id` in kind-11 markers, otherwise B (retain it and disclose it in the export warning).

Decided by the operator, 2026-12-24: OD-1 A (a measured bound under stated conditions with an explicit degraded status); OD-2 B (184 days); OD-3 A (an unset `audit_keep_days` keeps forever and status reads unbounded); OD-4 A (refuse to boot, with `preflight --upgrade` naming it first); OD-11 `hello-spirit`; OD-12 A (export refuses with a typed code while an erasure is open).

| Id | Decision | Options | Recommendation | Affected story | Requirements |
|---|---|---|---|---|---|
| **OD-1** | Disk guarantee against mandatory retention (architecture OD-2) | A: a measured bound under stated conditions, with an explicit degraded status when a legal hold, an open erasure or a missing audit key stops expiry or rotation. B: that plus an additive `audit_max_bytes` key that refuses new Spirit starts at the cap, running Spirits unaffected, as a later option. C: refuse appends at the cap | A. B can follow as an additive key. C stops the Host and is a log-before-deliver trade the operator must make explicitly. A keeps log-before-deliver and holds intact. No finite bound from rate, age and rotation alone covers holds or a missing key, so no unconditional bound is claimed | 36.5 | E36-REQ-40, E36-REQ-59, E36-REQ-76, E36-REQ-128 |
| **OD-2** | What "six months or more" means as a floor | A: 180 days. B: 184 days, the longest run of six calendar months. C: calendar-month arithmetic, with the key counted in months | B. The parent says "six months or more", and 180 days falls short of six calendar months in some spans; 184 never does, and the key stays in days. The architecture contract uses 184 too | 36.5 | E36-REQ-36, E36-REQ-37, E36-REQ-43, E36-REQ-60, E36-REQ-79 |
| **OD-3** | Default when `audit_keep_days` is unset | A: keep forever, with audit status reading unbounded. B: expire at the floor plus a margin. C: expire at one year | A. Deleting audit evidence by default is a destructive change no decision authorises, and the absent key keeps the closed behaviour (spine AD-15) | 36.5 | E36-REQ-41 |
| **OD-4** | Upgrade of a Host configured below the new floor | A: refuse to boot, with `preflight --upgrade` naming it first. B: clamp to the floor and warn for one release. C: keep the old value | A. It matches the E35 closings that took no warning release, and the preflight report gives the fix before the switch | 36.5 | E36-REQ-36, E36-REQ-43 |
| **OD-5** | `maosctl audit verify-segments` with no key to check signatures | A: exit non-zero and say signatures were not checked. B: keep exit zero with a warning. C: require an explicit unchecked flag for exit zero | A. A pass that checked nothing contradicts E36-INV-2. The change is to an existing command's exit status | 36.2-C | E36-REQ-63 |
| **OD-6** | Host signature policy when the operator sets none (the verifier has no default, E36-REQ-107) | A: Ed25519 and one valid signature. B: the Host refuses to verify until a policy is set | A. Absent means the closed, narrowest accepted set (spine AD-15) and matches day-one signing | 36.1 | E36-REQ-107, E36-REQ-70 |
| **OD-7** | SLSA build level (architecture OD-3) | A: ship the offline layer, claimed as Build L1 (L2 needs a hosted attestation). B: also add the GitHub artifact attestation and BuildKit SBOM and provenance flags for the container, claimed L2 with online verification and an optional offline bundle; it needs `id-token: write` and `attestations: write` on the release job and a pinned action | A in 36.7. B is decided separately and does not block 36.7; the offline layer is the INV-4 path. REQ-48 claims only L1 until B is approved | 36.7 | E36-REQ-48 |
| **OD-8** | How SBOM and provenance are signed | A: list them in `SHA256SUMS` signed by the release key. B: keyless signing. C: both | A. It verifies offline against a key already pinned (INV-4). Keyless needs online trust roots, or a bundled root that is its own decision | 36.7 | E36-REQ-49, E36-REQ-52 |
| **OD-9** | Erasure inside the retention floor | A: an erasure scrubs rows younger than the floor, with a signed scrub receipt. B: the floor wins and the erasure waits | A. The floor guards against age-based expiry, and the existing forget path is a lawful operation | 36.5 | E36-REQ-34, E36-REQ-60 |
| **OD-10** | The named machine for the baseline and paired runs (architecture OD-4) | A: a named quiet workstation, recorded by description, paired runs each time. B: a dedicated self-hosted runner. C: a shared CI runner, paired runs only | A now, B when one exists | 36.0 | E36-REQ-01, E36-REQ-03, E36-REQ-04, E36-REQ-05 |
| **OD-11** | Which first-party Spirit is the real case (architecture OD-5) | `hello-spirit`, or another Spirit from `spirits/`, that completes a directed task with no paid call. A rotation is forced through the `audit rotate` door verb (architecture C-10) | `hello-spirit`, the smallest and deterministic | 36.3 | E36-REQ-24, E36-REQ-58 |
| **OD-12** | Export while an erasure is open | A: refuse with a typed code. B: snapshot and mark the open erasure in the bundle | A. A scrub in flight leaves rows in a state no checkpoint should attest | 36.3 | E36-REQ-17 |
| **OD-13** | A scrub when the evidence key is unavailable (architecture v1.1.0, owner 36.2-B) | A: proceed with a live scrub unreceipted; the row reads `scrub_unreceipted` (non-pass), and a sealed scrub with no key is refused up front as today. B: refuse the live scrub as well | A (architect). An erasure obligation must not wait on a key. The INV-5 case for B (a control that cannot decide refuses) does not apply, because the scrub is the obligation and not a guarded action, and the non-pass keeps the gap visible | 36.2-B | E36-REQ-34, E36-REQ-150, E36-REQ-151 |
| **OD-14** | Whether the scrub marker row carries a `principal_id` (architecture v1.1.0, owner 36.2-B) | A: change new kind-11 markers to carry the forget intent id instead of `principal_id`. B: keep `principal_id` and disclose it in the export warning | A if 36.2-B's search finds no consumer of the field; otherwise B (architect). INV-11 keeps identifying data out of signed records, which favours A | 36.2-B | E36-REQ-34, E36-REQ-35 |
| **OD-15** | Backfill pace (architecture v1.5.0) | A: backfill windows start at least 200 ms after the previous one ended, steady 20 ms unchanged, proved on the real implementation in 36.2-D. Other options and their cost are in design AD-26 | A (architect). The 36.0 spike showed 20 ms failed and 200 ms stayed inside every bound on that machine and load. **Decided by the operator, 2026-12-24: A (2026-12-24).** backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story | 36.2-A, 36.2-D | E36-REQ-121, E36-REQ-122 |

**Mapping to the architecture's register.** Architecture OD-1 (retention ruling) is split here into OD-2 (floor value), OD-3 (unset default), OD-4 (upgrade of Hosts below the floor), OD-5 (`verify-segments` exit status) and OD-9 (erasure inside the floor). Architecture OD-2 is OD-1, OD-3 is OD-7, OD-4 is OD-10, OD-5 is OD-11. OD-6, OD-8 and OD-12 are from this PRD. OD-13 and OD-14 are from the architecture; their recommendations are Winston's (v1.2.0). This table is the single register.

## Open questions

For the architect (Winston), who settles them in the epic's technical design before the story they block. The operator settles the last four.

| Id | Question | Owner | Needed by | Blocks |
|---|---|---|---|---|
| **E36-OQ-1 Leaf definition and erasure** (settled by AD-25) | What a leaf commits to, and how a forget scrub of a sealed frame (ADR-072 decision 6 reseals the segment) or of a live payload (rewritten with a redaction marker) leaves the tree verifiable: a leaf over the redacted form or a scrub tombstone leaf. A re-signed rewritten prefix is not an option, because the auditor's saved head must still be extended (E36-REQ-29). Winston is choosing the leaf contract now and it must satisfy E36-REQ-29 and E36-REQ-78. The existing Merkle tree is a sorted set over frame ids and cannot serve as the insertion-ordered tree; whether any of it is reused. Which rows and side tables the tree covers | Architect | Before 36.0, because the golden bytes depend on it | E36-REQ-34, E36-REQ-35, E36-REQ-31, E36-REQ-29, E36-REQ-78 |
| **E36-OQ-2 Tree across rotation and expiry** (settled by AD-26) | What is stored so a head over rows 1..N still verifies rows after an old segment expired. How the first checkpoint backfills a large pre-existing log at upgrade, in time and bytes. How a signed expiry range is written so that holes in the middle are accounted | Architect | Before 36.0 | E36-REQ-10, E36-REQ-38, E36-REQ-05, E36-REQ-72 |
| **E36-OQ-3 Bundle layout without schema v1 change** (settled by AD-28 and AD-27) | Companion files beside v1 bundles and segments (this PRD's assumption) or an additive field. How E37's v2 absorbs them. Whether the verifier reads a directory, an archive or both. Companion files beside a v1 bundle can be removed, which leaves a valid-looking v1 bundle, so the signed marker (E36-REQ-83) must live inside a signed file: which one, without breaking the v1 strict parser | Architect | Before 36.0 | E36-REQ-16, E36-REQ-18, E36-REQ-83, E36-REQ-84 |
| **E36-OQ-4 Verifier runtime and independence** (settled by AD-29) | Settled by the architecture: a standard-library-only Python verifier, with an import allow-list gate. Left: how Ed25519 and the Merkle and note code are provided without a dependency (DEP-1, `check_dependency_closure`, `check_export_control`) | Architect | Before 36.1 | E36-REQ-20, E36-REQ-21 |
| **E36-OQ-5 Interval and scheduling** (settled by AD-26: 60 s default, 10 to 86400) | Default interval, allowed range, behaviour when idle, and the relation to the rotation timer and the forced checkpoint at export | Architect | Before 36.2 | E36-REQ-06, E36-REQ-11 |
| **E36-OQ-6 Key custody and the pinned list** (settled by AD-27) | The audit seed signs checkpoints; migrating the single `signature_block` (signing SHA-256 of the canonical JSON) to the AD-2 list without breaking issued artifacts; the key id derivation; how a key rotated inside a long retention window stays verifiable; what shape the auditor's pinned list takes; region-derived keys. The key id derivation and the pinned-list format are frozen by the fixture | Architect | Before 36.0 | E36-REQ-08, E36-REQ-22, E36-REQ-107 |
| **E36-OQ-7 Retention amendment** | Writing the ADR-072 amendment that records the operator's rulings OD-1 to OD-5 and OD-9, and the checkpoint coverage of rotation, scrub and expiry | Operator, architect | Before 36.5 | E36-REQ-36 to E36-REQ-43, E36-REQ-59, E36-REQ-60, E36-REQ-63 |
| **E36-OQ-8 Failure-mode row semantics** (settled by AD-31: `closed`) | The checkpoint control guards the claim of coverage and the export, not the append. Confirm this reads as `closed` under spine AD-11, with appending unaffected | Architect | Before 36.2 | E36-REQ-12, E36-REQ-13 |
| **E36-OQ-9 Baseline machine** | OD-10 is assumed, not decided: the operator started 36.0 on 2026-12-23 with the development workstation assumption stated and may change it. The perf runner is in shadow mode and may not exist (ADR-068) | Operator | Does not hold 36.0 | E36-REQ-01, E36-REQ-03 to E36-REQ-05 |
| **E36-OQ-10 SBOM subjects and format** (format, generator and signing settled by AD-33; level claim is OD-7) | SBOM format and generator (a new tool needs a DEP-1 ruling). The primary subjects (the release ships binaries, packages, recipes, a Python script and checksum files, and a script does not carry the Rust lock) and the evidence companions. SLSA level and signing are OD-7 and OD-8 | Architect | Before 36.7 | E36-REQ-47 to E36-REQ-52, E36-REQ-87 |
| **E36-OQ-11 Replay verifier** (settled by AD-32: bundle replay only, shared Rust code acceptable) | Whether replay verification shares code with the producer (acceptable, replay is not the audit). Replay today reads a bundle's entries, so whether a Host-side replay of the live log is also meant | Architect | Before 36.6 | E36-REQ-44 to E36-REQ-46 |
| **E36-OQ-12 Rotation in the real run** (rotation settled by C-10: forced through the `audit rotate` door verb) | The Spirit remains open under OD-11. Whether a run with no paid call writes enough rows to rotate, or the journey lowers the rotation threshold for the test | Architect | Before 36.3 | E36-REQ-24, E36-REQ-58 |
| **For E37** | A checkpoint attests the log as the Host held it at signing time; a head older than the newest is not detectable without a witness. E37 owns the cosignature, the truncated-tail test and the freshness claim | E37 | E37 inception | E36-REQ-28, E36-REQ-55 |
| **For E40** | The foreign-agent bundle uses the same bundle and verifier. E40's exit verifies it | E40 | E40 exit | E36-REQ-20 |

## Assumptions

Each guess is tagged with its reason. None was confirmed by the operator; the run was headless.

- [ASSUMPTION: "Logged actions" means rows of the Transparency Log table. Frame-keyed side tables and live-only tables are outside the tree unless E36-OQ-1 adds them. Reason: AD-10 speaks of committed rows and a row is the unit the Host appends and seals.]
- [ASSUMPTION: A row scrubbed with a signed scrub receipt counts as verified; an expired row is outside the count with its range listed. Reason: erasure and expiry are existing, lawful operations, and counting them as failures would make OKR-2 unreachable.]
- Operator rulings and open questions are recorded in OD-1 to OD-15. OD-10's development workstation is an assumption, not a ruling; the operator can change it.
- [ASSUMPTION: The regression bound is the larger of 10% and the baseline's run-to-run spread for latency and throughput, and 10% for bytes per row. Reason: AD-10 leaves the append path untouched, so a larger shift signals leakage, while shared runners need a margin. PRD OQ-4 lets the architect sharpen it.]
- [ASSUMPTION: The comparison is a paired run on one machine, not a stored absolute number. Reason: shared CI runners vary run to run.]
- [ASSUMPTION: The baseline extends the NFR-Perf-2 harness with a file-backed log and a latency histogram. Reason: it is the project's own write-path instrument, but its in-memory log cannot show append latency to disk or disk growth, and no other append benchmark exists.]
- [ASSUMPTION: Story 36.0 is a story and not a note inside 36.1. Reason: AD-12 puts the golden set's commit before the epic's first story and lets a gate compare commit order; a separate first story gives that boundary, an owner Sofia can slice, and a home for the baseline.]
- [ASSUMPTION: The golden bytes are written by an independent generator from the leaf contract, and the verifier is not allowed to change them. Reason: INV-8 and the review finding that inputs chosen while the verifier is built can be chosen to match it.]
- [ASSUMPTION: Bundle companions sit beside v1 files and v1 stays unchanged. Reason: AD-6 puts audit v2 in E37, and the v1 schema forbids extra fields. Raised as E36-OQ-3.]
- [ASSUMPTION: The real case is a first-party Spirit that completes a directed task with no paid call, in a hermetic CI journey. Reason: the epic stub and the initiative Notes say a native Spirit's run counts, and paid evaluation needs an operator approval and a named spend cap. The result is observable and adds no E35 dependency beyond 35.1.]
- [ASSUMPTION: Replay marks entries beyond a validated head as `unverified_tail`, and replays them only with a flag. Reason: INV-5 wants the closed default, and replay of the newest rows is a common debugging act that an accept flag still allows.]
- [ASSUMPTION: The story map has eight stories, numbered 36.0 to 36.7 provisionally. Reason: the parent's epic map says about seven, and the golden-set rule needs its own first story; Sofia assigns final ids.]
- [ASSUMPTION: The default checkpoint interval and the exact leaf hashing are the architect's. Reason: PRD and spine leave both to E36's design; this document states behaviour, not encoding.]
