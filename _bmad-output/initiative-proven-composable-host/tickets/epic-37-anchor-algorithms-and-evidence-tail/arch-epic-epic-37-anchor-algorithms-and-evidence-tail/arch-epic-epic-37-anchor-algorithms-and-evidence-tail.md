---
title: "Epic 37 Anchor, algorithms and evidence tail — technical design"
template: arch-epic
version: 1.1.0
status: proposed
created: "2026-12-25"
revised: "2026-12-25"
companions: [contract.yaml]
sources:
  - ../epic-37-anchor-algorithms-and-evidence-tail.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../../solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
  - ../../epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - ../../epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - ../../epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md
---

# Anchor, algorithms and evidence tail: technical design

Winston's design for [the epic](../epic-37-anchor-algorithms-and-evidence-tail.md); [contract.yaml](contract.yaml) holds the shapes and the stories are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-2, AD-6 and AD-10 (with AD-3, AD-11, AD-12 and AD-15) and E36's `maos.e36.seams` v1.6.1, whose frozen items E37 leaves as they are. **Nothing is built.** Nine operator decisions (OD-1 to OD-8, with OD-4 split into 4a and 4b; section 3) were **Decided by the operator, 2026-12-25**, each as recommended; the register keeps the options, the evidence and the architect's recommendation next to the independent reviewer's. Everything else is the architect's engineering decision inside the spine, with its reason (section 2).

**v1.1.0** answers the independent review `FableAnchor` (twelve findings; section 18 says what each changed and where the architect disagrees). Code was read in the read-only worktree `/mnt/build/wt/36.6` (E36 stories 36.4 and 36.6 built, commit e2923b49) and in `tools/verify-evidence/verify.py` on 2026-12-25; paths with no prefix are relative to that worktree. Every outside fact carries its link and the date it was read. Section 17 lists what could not be confirmed. No build, test, benchmark or witness exchange was run.

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| The checkpoint note | `assemble_note` writes the origin, size and root lines, an empty line and one signature line per Ed25519 key: `base64(id4 || signature64)`, a 68-byte payload (`crates/maos-tlog/src/note.rs:90-122`, payload at `:113`). The hint is `SHA-256(origin || 0x0A || 0x01 || key)[:4]` (`:79-86`, type constant `:23`). The key name is the origin. | The note is already a C2SP checkpoint and the Host's key is already a vkey of type `0x01` named by the origin: what a witness is configured with. |
| Other signature lines are ignored | E36's verifier counts a line only when its name and hint match a pinned key with use `checkpoint`; every other line is ignored, "a witness cosignature from E37 on" (E36 `contract.yaml:245`; `verify.py:677-709`); the Rust reader accepts any line of five bytes or more (`crates/maos-audit/src/note.rs:250-300`). The fixture holds `note_unknown_signer_line_ignored` (E36 `contract.yaml:692`). The Python reader has no cap on signature lines (`verify.py:645-673`). | A cosigned note is a valid E36 note and an E36 verifier reads a cosigned bundle as before: no bundle schema bump. A 16-line cap would be new and would break 32 dual-key witnesses; none is added. |
| The witness text is frozen | The index's `witness` list must name the notes in `files` and each status must be `not externally witnessed`, else `format` (`verify.py:1561-1568`; E36 `contract.yaml:392`, `:246`); `build_verdict` and `report_text` print the same constant (`verify.py:2150`, `:2184`). | The index text can never fail a test of "marked not externally witnessed". The proof of the mark is the verifier output, the export summary and `audit status` (section 6). |
| The trust file is closed to anything but Ed25519 | `load_trust` refuses a top-level key outside five and an algorithm name other than `Ed25519` (`verify.py:554-575`, the key check `:559`, the name check `:569`); another vkey type loads and never verifies (`:595-600`). The Rust enum has one member (`crates/maos-audit/src/signature.rs:39-62`), `key_id` takes 32 bytes (`:204-212`), an entry's signature is 128 hex characters (`:390-397`), `SignaturePolicy` holds `accept_algorithms` and `required_signatures` (`:573-660`). | A second algorithm needs a trust schema v2 and a policy field for "this algorithm must be present". |
| No ML-DSA anywhere | `grep -l "ML-DSA\|MlDsa" crates` returns nothing; `Cargo.lock` has no `ml-dsa`, `fips204`, `libcrux` or `aws-lc`; it has `ring` 0.17.14 (`Cargo.lock:4401`), `ed25519-dalek` 3.0.0 (`:1291`), `sha3` (`:4797`), `signature` (`:4848`), `hybrid-array` (`:1916`). | A new dependency and a ruling (OD-3). |
| The signer is Ed25519-shaped | `KeySignature` holds a 32-byte key and a 64-byte signature (`crates/maos-tlog/src/signer.rs:20-23`); signing happens "outside every lock" (`crates/maos-tlog/src/cycle.rs:437-441`). | Generalised only in the deferrable signing story (37.11). Verification needs no change to the signer. |
| A head can be a no-op | `publish_head` returns `Ok(None)` when the leaf count equals the signed size and the root is the same (`cycle.rs:424-431`); it stores a head and updates `tlog_state` in one transaction (`:445-475`) and writes the signer file after (`:477`). | **Finding 1.** A log cut back to a head it had witnessed, with no new append, signs nothing; the stored note keeps its old, still valid cosignature. Section 9. |
| Checkpoint retention | `prune_checkpoints` keeps every checkpoint for seven days, then the last of each UTC day (`crates/maos-tlog/src/prune.rs:18-49`). Expiry stores exact tiles only for sizes retained at the time inside the range (`crates/maos-tlog/src/expiry.rs:439-445`). | A size a witness holds can be pruned while the witness still holds it. Section 5 pins it. |
| The proof from an earlier size | `since::answer_for` builds the consistency proof through `ExpiredNodes` (`crates/maos-tlog/src/since.rs:108-153`, `:144`): a size inside an expired block is answered from its tiles, and it returns `Abandoned` or `UnknownOrPruned` when it cannot. `ExpiredNodes` is `expiry.rs:361-410`. | The 36.2B2 tree lacked this and v1.0.0 of this design said the proof builder was missing; **in 36.6 it exists** (finding 10). The worker calls `answer_for`; there is no new proof builder. |
| What a proof read costs and locks | `AdapterRows::rows_between` calls `read_range` (`crates/maos-iac/src/adapter/transparency_log/checkpoint.rs:378-398`), which takes the rotation gate for the registry read (`:491`); `with_reader` takes the cycle's reader mutex (`:460-472`). | **Finding 4.** The worker uses its own read connection; the gate is taken only for the registry read and never across a request. The claim "no lock held" of v1.0.0 was wrong. |
| Export | `export_evidence` (`crates/maos-iac/src/adapter/transparency_log/export.rs:979`) forces a head and reads the advertised head in `cover` (`:1125-1140`, the force at `:1132`), snapshots (`:1153`) and writes `head.note` as `checkpoint.note` (`:1240`); `earlier.note` and `consistency.json` come from `--since` (`crates/maos-cli/src/cli.rs:691-692`, `crates/maos-cli/src/evidence.rs:101`). | An export always makes a fresh, unwitnessed head or no head (finding 1). The witness refresh must land between the force and the read of the head note. |
| Failure rows | `try_journal` writes one telemetry row per episode and survives a full disk (`checkpoint.rs:895`); `note_failure` keeps the episode (`:857`). `force_checkpoint` is `:955` (its doc, `:950-954`, demands no gate, no erasure flock and no adapter mutex); `run_cycle` is `:812`, `run_checkpoint_loop` `:1008`, `evidence_since` `:1219`. | The witness reuses the journal pattern. |
| The cycle task | `spawn_evidence_cycle` (`crates/maos-bin/src/evidence_cycle.rs:172`), `spawn_with` (`:229`), `start_task` (`:242`). | The workers start beside it. |
| The outbound seam | `OutboundClass` has twelve names (`crates/maos-domain/src/outbound_declaration.rs:27-44`); `witness` is not one. `PolicedIo::http_post_exchange` returns a non-2xx status and body as data and refuses a 3xx (`crates/maos-domain/src/outbound.rs:685-700`); `http_post` collapses a non-2xx into an error (`:672`). The factory has `Inner::TimedHttp(Timeouts)` (`crates/maos-bin/src/outbound_io.rs:162-163`, built at `:202-208`): connect, io and overall timeouts, a 64 KiB response cap, no redirects, webpki roots only (`crates/maos-secrets/src/timed_http.rs:41-71`). The kernel adapter has no timeouts, and ureq 2.12 applies none to the DNS lookup (`timed_http.rs:42-45`). | **Finding 4.** The witness class uses `Inner::TimedHttp`, never the kernel adapter; because DNS is unbounded every exchange runs on a detached thread and every wait for it is a bounded channel receive. Plain http only to a declared literal loopback address. |
| Byte accounting | Every evidence row and byte is charged to `tlog_state.store_bytes` in its own transaction (`crates/maos-tlog/src/store.rs:25-58`); a `tlog_checkpoint` row costs 48 column bytes plus the note and 8 overhead (`crates/maos-tlog/src/schema.rs:38`); `TABLES` has eleven names (`:13-25`). | Appended note lines charge their bytes; a twelfth table follows. |
| No witness control row | `docs/controls/failure-modes.toml` has no `witness` row (grep); its header names the one permitted exception (`:9-10`) and E35's contract allows `unwitnessed_continue` only on the id `witness` (E35 `contract.yaml:23-55`). | 37.4 adds the row. |
| Air gap | `air-gap = []` compiles out networking (`crates/maos-bin/Cargo.toml:37`); `online-adapters` carries the HTTP stack (`:36`). | Workers live behind the network shape; offline commands exist in every shape. |
| Export control and hygiene | `REQUIRED_CRYPTO_PRIMITIVES` names six primitives (`xtask/src/check_export_control.rs:39-46`); `deny.toml:55` is `multiple-versions = "deny"`. | ML-DSA-44 joins the gate and the ECCN document in 37.2. |
| I1 | After a mediation failure the local path proceeds under host-grant authority (`crates/maos-bin/src/worker_spawn.rs:1771-1779`); `refuses_spawn` returns false for `KernelPolicyDenied` (`:908`) and refuses the others only on a fleet admission or a remote spawn (`:902-912`, `:1755`). | OD-7 (outside E37). Neither option closes I1: the absent grant still spawns untokened. |

## 2. Decisions made here

The architect's decisions inside the spine; each can change without a frozen E36 byte. None is an operator ruling.

| Decision | Reason |
|---|---|
| **The protocol is C2SP tlog-witness v1.1.0** with tlog-cosignature v1.1.0, signed-note v1.1.0 and tlog-checkpoint v1.1.0 (section 4). | The spine and the PRD already say "C2SP checkpoint and witness format"; E36's note already is that format; it has several independent implementations. |
| **Cosignatures ride as extra lines of the stored note.** No new bundle member, no bundle v2. | E36 verifiers ignore them (section 1); E36's fixture, verifier and issued evidence stay as they are. |
| **The witness policy is a C2SP tlog-policy file** read through a new flag, not new trust-file fields. | The trust file's keys are exactly five and frozen (`verify.py:559`); tlog-policy is the standard way to say "k of these". |
| **One detached worker thread per witness**, each with its own read connection; export asks go through the same single in-flight slot; every wait is a bounded receive. | Finding 4. One black-holed name must not stall another witness, a head or an append, and DNS cannot be timed out inside the HTTP client. |
| **The pointer, the pin and every printed "cosigned size" come from a verified 200 only.** A 409 size is stored apart as `claimed_size` and printed as the witness's claim. Each proof is self-verified before it is posted. A second 409 in one attempt is `conflict`. | Finding 3. A witness's unsigned number must not be able to make the Host print "rolled back" or "new origin needed". |
| **One `tlog_witness` row per witness**, with a list of keys. | Finding 9. A witness keeps one state per origin whatever number of keys it signs with. |
| **The export refreshes its head once and replaces the line**; the verifier gets `--witnessed-after UNIX`, class `witness_stale`. | Finding 1. A quorum shows only that a witness saw this head at some time; freshness is the auditor's number because the verifier reads no clock. |
| **`truncated_tail` is raised on the Host signature of the supplied larger note alone**; its quorum is reported apart. | Finding 7. Stripping the cosignature lines must not hide a cut the Host itself signed. |
| **A Host cannot be its own witness**: boot and the verifier refuse a witness key equal to a pinned Host key or a witness named by the origin. | Finding 6. |
| **ML-DSA-44 is the second algorithm**, as note type `0x06` and as an `ML-DSA-44` entry in the AD-2 list. **Verification ships first (37.2, 37.7); Host signing and the v2 writers are one deferrable story (37.11).** | Finding 8 and the review's OD-2 option: the witness lane must not depend on the signing decision. |
| **The v2 trust-file writer fills `required_algorithms` with what the Host signs**, and the verifier prints the list and warns when it is empty. | Finding 5: downgrade refusal must not be off by default. |
| **A 429 has its own state `rate_limited`; a witness timestamp ahead of the Host's clock is kept and journaled, never dropped.** | Finding 11. |
| **Receipts and the bundle index stay Ed25519.** | AD-2 signs checkpoints and manifests, never rows; OD-2 names the consequence. |
| **The export is named an inclusion-proof export**, and the PRD sentence should be amended. | The review's OD-5 premise: the record in `extra` is MAOS-only and unauthenticated, so it is not an agent receipt. |
| **E36's `--consistent-with` outcome for a larger supplied head stays `inconsistent_head`** (`verify.py:2061-2064`). | The E36 fixture holds it. |
| **The three invariant witness gaps are not stories here** (OD-7, OD-8). | Review: invariant-test witnesses owned by 21-10 under OKR-1; the release journey must not wait on them. |

## 3. Operator decisions

All nine rows were **Decided by the operator, 2026-12-25** (list after the table); no story waits on an open decision any more. "Holds" below records the stories each row held before the ruling. The first recommendation is the architect's, the second the reviewer's (`FableAnchor`).

| ID | Question | Options and consequence | Evidence | Recommendations | Holds |
|---|---|---|---|---|---|
| **OD-1** (PRD OQ-10) | Which witness to test against, and who runs it? | **A.** CI runs a pinned reference witness (`litewitness`, Go, BSD-3-Clause) for every automated test; one recorded run against a witness on the witness-network testing or staging list is an operator task and a claim boundary. **B.** Only a public witness (no deterministic CI). **C.** The operator runs their own witness as the production witness. **D.** A witness written in this repository (shares our reading of the spec). | No production witness list exists (https://witness-network.org/witness-tables/, 2026-12-25). Joining is by email to a human-read list; maintainers "may ignore requests from AI agents" (https://witness-network.org/participate/). Added by the review: the monitoring GET exists only in v1.1.0 and is a SHOULD; `litewitness` registers only `POST /add-checkpoint` (torchwood `internal/witness/witness.go:102`, read 2026-12-25) and TrustFabric's page says v0.1.0, so a witness-served note may not exist; option C needs a public-CA certificate or a loopback tunnel because the Host's https trusts the webpki root set only (`crates/maos-secrets/src/timed_http.rs:71`); the network asks that a configured log is never removed. | Architect **A**. Reviewer **A**. Same. | 37.0, 37.10 |
| **OD-2** (PRD OQ-10) | Is ML-DSA-44 required on day one? | **A.** Verify and sign now. **B.** Ed25519 only. **C.** ML-DSA-44 for witness cosignatures only. **E (added by the review).** Verify ML-DSA-44 everywhere now (`verify.py`, Rust, witness `0x06` lines, trust v2 and v2 manifests read); Host signing and the v2 writers later. | PRD OKR-2 Good does not need it; AD-2 says E37 adds verification and opt-in signing; tlog-witness says witnesses SHOULD use ML-DSA-44 (https://c2sp.org/tlog-witness@v1.1.0) and TrustFabric's staging witness publishes a key of each type (https://transparency.dev/witnesses/, 2026-12-25). Consequence of A or E: receipts and the index stay Ed25519 (section 14). | Architect **E** (changed from A in v1.0.0: it lets the witness lane ship while OD-3 and OD-4b are argued). Reviewer **E**. Same. | 37.0, 37.2, 37.7, 37.11 |
| **OD-3** | New dependency: an ML-DSA-44 library | **A.** RustCrypto `ml-dsa` pinned `=0.1.3` (Apache-2.0 OR MIT), verification only here. **B.** `fips204` 0.5.2 (MIT OR Apache-2.0; `rand_core` 0.6.4 beside the two locked versions, so a `deny.toml:55` skip). **C.** `libcrux-ml-dsa` 0.0.13 (Apache-2.0). **D.** `aws-lc-rs` 1.20.0 (a C library build). | Advisories (RustSec page opened and OSV queried, 2026-12-25): `ml-dsa` RUSTSEC-2025-0144 (timing side channel in signing, patched at 0.1.0-rc.3), GHSA-5x2r-hc65-25f9 / CVE-2026-24850 (verification accepted repeated hint indices, fixed rc.4), GHSA-h37v-hp6w-2pp8 (UseHint off by two, fixed rc.5), none open against 0.1.3. `fips204` RUSTSEC-2026-0682 (32-bit overflow in verification, patched 0.5.1) and RUSTSEC-2026-0707 (secret-dependent branches, patched 0.5.2, the latest release). `libcrux-ml-dsa` RUSTSEC-2025-0133, 2026-0076, 2026-0077 (response-norm check in verification), 2026-0125 (AVX2 verification), 2026-0126, all patched by 0.0.9. `aws-lc-rs` not queried. Metadata: `ml-dsa` 0.1.3 MSRV is 1.87 on crates.io (the 1.91+ badge is on the repository's master README, so the MSRV question closes); it adds `module-lattice` and `shake` and needs `ctutils` 0.4.7 or later (lock has 0.4.5, `Cargo.lock:1064`); its README says it has never been independently audited. Reading: every candidate had verification bugs in 2026, all patched in the pinned version; the signing-side timing advisories do not reach a verify-only use because no secret is held; they come back with 37.11. Cross-vectors check verification, not signing. | Architect **A, verify-only, `=0.1.3`**. Reviewer **A, verify-only, `=0.1.3`**. Same. | 37.2, 37.11 |
| **OD-4a** (spine SQ-3, PRD OQ-12) | Does v1.2.0 carry ML-DSA-44 verification and the reading of the audit v2 schemas? | **A.** Yes. **B.** No: stories 37.2 and 37.7 move and the witness lane runs on Ed25519 and `0x04` only. | AD-6 puts the audit v2 schemas in E37 inside v1.2.0; reading adds code and no change to any artifact a default Host writes. | Architect **A**. Reviewer **A**. Same. | 37.2, 37.7 |
| **OD-4b** | Does v1.2.0 carry Host ML-DSA signing and the v2 writers? | **A.** Yes, opt-in. **B.** No: story 37.11 moves to the next minor and nothing else changes. | The split is the review's: in v1.0.0 option B moved the Rust `0x06` verification that the worker needs and was not actually isolated (finding 8); after the split it is. Writing adds the dependency's signing path and its timing advisories. | Architect **B**. Reviewer **B**. Same. | 37.11 |
| **OD-5** | What "receipt export" means, its honest name and its format | **A.** An inclusion-proof export: one logged row as a C2SP `tlog-proof` (the `extra` line holds the row record and leaf hash), with the PRD sentence amended. **B.** Agent Receipts protocol (Obsigna). **C.** IETF individual draft `draft-sahu-agent-action-receipts-01`. **D.** SCITT COSE receipts. | The PRD says "map to the Agent Receipts protocol or the IETF individual draft; no MAOS-only format" (solution design line 150) and "Never: a MAOS-only receipt format". B and C need a signature per action; AD-10 says rows are not signed. C is "not endorsed by the IETF" and expires 2 June 2027 (https://datatracker.ietf.org/doc/draft-sahu-agent-action-receipts/, 2026-12-25); B's SDKs share one author by its own statement (https://github.com/agent-receipts/obsigna). A uses https://c2sp.org/tlog-proof (untagged, last changed 2026-11-11) and torchwood implements `VerifyProof`. D needs CBOR and COSE in a standard-library-only verifier. The review adds the honest point: the `extra` record is MAOS-only and unauthenticated, so this is an inclusion-proof export and not an agent receipt. | Architect **A under the name inclusion-proof export**. Reviewer **A under that name**. Same. | 37.0, 37.8 |
| **OD-6** | May CI use Go and `filippo.io/torchwood` (reference witness and independent reader)? | **A.** Yes, for 37.8 and 37.10 only, pinned by module hash, never in a shipped binary. **B.** No: tests use an in-repo witness (OD-1 D) and "another tool reads it" is not shown by an outside tool. | torchwood's licence read from the GitHub licence API (BSD-3-Clause, 2026-12-25); that a Go toolchain and the witnesses run offline in the CI image is not verified. | Architect **A**. Reviewer **A**. Same. | 37.8, 37.10 |
| **OD-7** | I1: what a Worker launch does after kernel mediation refuses | **A.** Refuse except the absent `proc.exec` grant. **B.** Keep host-grant authority as a documented exception. **C (the recommendation of both).** Decide outside E37 under the 21-10 owner. | `crates/maos-bin/src/worker_spawn.rs:902-912`, `:1755-1779`, `:908`: the absent grant still spawns with no token, so neither A nor B closes I1; `docs/invariants/I1.md` names the gap as owed. | Architect **C** (changed from A in v1.0.0: the review's evidence is right). Reviewer **C**. Same. | none in E37 |
| **OD-8** (PRD OQ-16) | Who owns the I1, I2 and I4 witness gaps, and is the slice count right? | **A.** The gaps stay in E37 as three more stories. **B.** They go to the invariant-ledger owner 21-10 under OKR-1; E37 is eleven stories and one deferrable. | The PRD lists the gaps under E37 and sizes the epic at about 10; the gaps are invariant-test witnesses that share no code with the anchor and may touch the kernel (AD-1). | Architect **B** (changed from A in v1.0.0). Reviewer **B** with the merges. Same. | 37.0 |

**Decided by the operator, 2026-12-25:**

* **OD-1 A.** A pinned reference witness (`litewitness`) runs in CI for every automated test, plus one recorded run against a witness on the witness-network testing or staging list; the production witness is named by the operator, no default.
* **OD-2 E.** ML-DSA-44 is verified everywhere now (standalone verifier, Rust, witness `0x06` lines, trust v2, v2 manifests read); Host signing later.
* **OD-3.** The `ml-dsa` crate pinned `=0.1.3`, verification only.
* **OD-4a.** Yes: v1.2.0 carries ML-DSA-44 verification and the reading of the audit v2 schemas.
* **OD-4b.** No for v1.2.0: Host signing and the v2 writers wait for the next minor; story 37.11 is deferred and stays in the table.
* **OD-5 A.** One `c2sp.org/tlog-proof` per logged row, under the name **inclusion-proof export**. The PRD and the epic's Done when still say "receipts" and should be amended; neither file is changed here.
* **OD-6.** Yes: Go and torchwood, CI only, pinned by module hash, never in a shipped binary.
* **OD-7.** The I1 Worker-launch rule is decided outside E37.
* **OD-8 B.** The I1, I2 and I4 witness gaps move to 21-10 under OKR-1 (the hand-over is a note in `_bmad-output/implementation-artifacts/21-10-invariant-ledger-proofs.md`); E37 is eleven stories plus the deferred signing story.

## 4. Seam W1: the witness protocol

**Alternatives.** An outside anchor can (1) refuse to cosign a head that is not an append of what it saw (fork and rollback detection) and (2) timestamp. Only the first answers a truncated tail.

| Option | Detects fork and rollback | Offline check with the standard library only | Cost and exposure | Verdict |
|---|---|---|---|---|
| **C2SP tlog-witness v1.1.0** with tlog-cosignature v1.1.0 (https://c2sp.org/tlog-witness@v1.1.0) | Yes: the witness checks an RFC 6962 consistency proof against its latest head for the origin | Yes: lines verify with the witness's key; a tlog-policy file says how many | One small POST per head; the witness learns origin, size, root, cadence | **Chosen** |
| Sigsum's earlier witness protocol | Yes | n/a | n/a | Superseded: log-go "implemented the new witness protocol" (https://gitlab.sigsum.org/sigsum/core/log-go/-/blob/v0.16.0-dev.0/NEWS); `witness.md` moved (https://github.com/sigsum/sigsum/blob/main/witness.md) |
| RFC 3161 time-stamp authority (https://www.rfc-editor.org/rfc/rfc3161) | No: it keeps no log state to compare | Needs CMS and X.509 parsing | Public TSAs see each hash | Rejected as the anchor; a possible freshness add-on |
| OpenTimestamps (https://opentimestamps.org/) | No | Needs calendar proofs and Bitcoin headers | Hours of latency | Rejected |
| Publishing heads to a public log | Depends on that log's witnessing | Needs that log's tile rules | Public exposure of every head | Rejected |
| An operator-run witness | Yes | Yes | Operator cost | The first row with the operator as witness operator (OD-1 C) |

**Versions (read 2026-12-25).** signed-note, tlog-checkpoint, tlog-cosignature and tlog-witness are tagged `v1.1.0` on one commit (`b2dd9892…`, 2026-10-07; GitHub tags API). tlog-cosignature v1.0.1 (2026-03-28) has no ML-DSA-44 text. tlog-policy and tlog-proof are untagged, last changed 2026-11-11; 37.0 pins each by the digest of the page text it read. The reviewer diffed v0.1.0, v1.0.0 and v1.1.0: the request body is identical; the responses differ (same size with another root is 409 before v1.1.0 and 422 after; the monitoring GET is "TBD" before v1.1.0). I did not re-diff; 37.0 records it.

**The exchange** (`add-checkpoint`):

1. A worker reads the newest stored head `(size, root, note)` and its witness's `cosigned_size` (0 when none).
2. It builds the proof with `since::answer_for` from `cosigned_size` to the head and **verifies it locally with `verify_consistency`** (`crates/maos-tlog/src/proof.rs:185-235`) against the two stored roots before anything is sent. The body is `old <N>`, zero to 63 proof lines, an empty line, the note as stored. The Host's Ed25519 line has the key name equal to the origin, the vkey a witness is configured with: `maos/tlog/v1/<id>+<id4 hex>+base64(0x01 || key)`, the E36 trust-file vkey (E36 `vkey_exact`).
3. It POSTs through the `witness` outbound class with `Inner::TimedHttp` and `http_post_exchange`.
4. **200:** keep only lines that name a configured key of this witness and verify over the stored note; replace an older line of the same key; store; set `cosigned_size`, `cosigned_root`, `cosigned_unix`. A time ahead of the Host's clock is kept and one `witness.clock_skew` row is journaled. **409:** store the size as `claimed_size`, retry once in the same attempt with it as `old` and a new self-verified proof; a second 409 is `conflict` (this also covers a pre-v1.1.0 witness that answers 409 for the same size with another root). **422:** retry once through the 409 path if the pointer was stale, a second is `conflict`. **429:** `rate_limited`. **5xx, timeout, refused, DNS:** `unreachable`. **403, 404, 400, 3xx:** `rejected`.
5. The worker never trusts a line it did not verify and never moves `cosigned_size` except on a verified 200.

**Cosignature bytes.** A line is `U+2014 SP name SP base64(id4 || timestamp_u64be || signature)`. Type `0x04` (Ed25519): 76-byte payload, 104 characters; the message is `cosignature/v1 LF`, `time <decimal> LF`, then the note text. Type `0x06` (ML-DSA-44): 2,432-byte payload, 3,244 characters; the message is the `CosignedSubtree` structure (12-byte label `subtree/v1 LF NUL`, a one-byte length and the cosigner name, the timestamp, a one-byte length and the origin, `start` 0, `end` the size, the root) and the signature is FIPS 204 `ML-DSA.Sign` with an empty context. torchwood signs and verifies with no context (`cosignature.go:70`, `:342`, `:430`; https://github.com/FiloSottile/torchwood/blob/main/cosignature.go, 2026-12-25); the C2SP text names none, and FIPS 204's default being empty is an inference (the FIPS text was not opened), so 37.0 captures vectors from two implementations. ML-DSA cosignatures do not cover extension lines; a MAOS note has none. Both shapes pass the strict readers (`crates/maos-audit/src/note.rs:298-301`, `verify.py:670`).

## 5. Seam W2: the consistency proof a witness needs

**How the Host obtains it.** Through `maos_tlog::since::answer_for(conn, cosigned_size, head, leaves)` (`since.rs:108-153`), which builds an RFC 6962 consistency proof (`proof.rs:103-116`) over `ExpiredNodes` (`:144`). It runs on the worker's own read connection with the leaf source of `AdapterRows`; `read_range` takes the rotation gate for the registry read (`checkpoint.rs:491`), before the request and never during it, as the cycle's window reads do. `Abandoned` (a resume gave that size up) maps to state `conflict`; `UnknownOrPruned` to the code `witness_size_unprovable`. Completed 1,024-leaf blocks come from `tlog_node` and the stored tiles; only the two ragged edges read rows, about two blocks at most (`crates/maos-tlog/src/store.rs:267-269`; an inference, not a measurement: 37.3 records the time on the largest log the E36 harness prefill builds).

**The pointer.** `tlog_witness` has one row per witness (finding 9). `cosigned_size` and `cosigned_root` are written only from a verified 200. `claimed_size` is a 409 body, unverified. `sent_size` is the head in flight. A restart between send and store leaves `cosigned_size` one head behind: the next request carries a stale `old`, the witness answers 409, the Host retries once with the claimed size and a self-verified proof; that size is one the Host signed and stored, because it submits only stored heads.

**Local evidence that a witness is ahead.** If `cosigned_size` (verified) is above the head being submitted, the Host does not POST: it sets `behind_witness` ("a witness cosigned a larger head than this log now has") on its own evidence. A restore that took the table back with it loses that evidence and the witness's 409 is then only a claim (`claims_ahead`).

**The pin.** `prune_checkpoints` deletes every checkpoint older than seven days that is not the last of its UTC day (`prune.rs:22-49`); the delete gains `AND size NOT IN (SELECT cosigned_size FROM tlog_witness UNION SELECT sent_size FROM tlog_witness)`. Expiry stores tiles for the retained sizes inside a range (`expiry.rs:439-445`), so a pinned row gets its tiles. A pin cannot help if the table was lost or the operator replaces the witness: a new witness starts at 0 and needs no proof; an old witness holding an unprovable size means a new origin (E36 `new_origin_evidence`), documented in `audit status`.

**Bytes.** The table and every appended note byte are charged to `tlog_state.store_bytes` in the same transaction (`store.rs:25-58`); appended bytes carry no extra row overhead.

## 6. Seam W3: the witness is unreachable

**The rule** (INV-5, AD-10, AD-11): the witness is the one control whose failure mode is `unwitnessed_continue`. Whatever happens to a witness, appends are untouched, heads are signed on the cycle's own cadence, no cosignature is added, nothing is queued and nothing is described as witnessed that is not.

**Why it holds by structure (finding 4).**

* One detached thread per configured witness, started beside `spawn_with` (`evidence_cycle.rs:229`). It never runs inside `run_cycle` (`checkpoint.rs:812`) or `force_checkpoint` (`:955`). A black-holed name stalls its own worker and no other.
* Each worker opens its own read connection (`open_log_connection` with `LogRole::ReadOnly`) and never the cycle's reader mutex (`checkpoint.rs:460-472`). The only lock it takes is the rotation gate for the registry read, before the request.
* The request uses `Inner::TimedHttp` (connect, io and overall timeouts, a 64 KiB cap), because the kernel adapter has none (`timed_http.rs:42`). Because ureq does not bound DNS (`:43-45`) and `PolicedIo` resolves the name before the call, the thread itself is the bound: nothing waits for it except through a bounded channel receive.
* A witness that answers 409 or 422 to every request is `conflict`, and `conflict` backs off like a failure (15 s doubling to one hour): one request per step, no spin.
* The worker writes once per accepted response through the cycle's write path (`cycle.rs:445`).

**States per witness.** `none_configured`, `never`, `witnessing`, `unreachable`, `rate_limited`, `behind_witness`, `claims_ahead`, `conflict`, `rejected`.

**What marks a checkpoint "not externally witnessed" (finding 11).** Nothing is stored as a flag: a head is externally witnessed by `W` exactly when its stored note holds a line of `W` that verifies. The mark is printed by `maosctl audit status`, by the export summary (standard output, naming every witness, whether its refresh arrived and why not) and by the verifier. The bundle's index keeps E36's frozen text for every note (`verify.py:1561-1568`); that text cannot fail a test, so the tests read the verifier output and the export summary, not the index.

**Episodes.** One telemetry row per transition: `witness.unreachable`, `witness.recovered`, `witness.behind`, `witness.claims_ahead`, `witness.conflict`, `witness.clock_skew`, through `try_journal`; telemetry, never evidence.

**Export refresh (finding 1).** An export forces a head (`export.rs:1132`). Between that force and the read of the head (`:1125-1140`) the export asks each worker once, through the worker's single in-flight slot, to submit the head (same size and root with the witness's `old` equal to the head's size returns 200 with a fresh time) and waits on a bounded receive up to `audit_witness_export_wait_secs` (default 20, 0 means do not wait). It never opens a second request to a witness that is already mid-request. A fresh line replaces the old one; a refusal leaves the old line with its old time and the summary says so. With no line at all it ships the latest witnessed note as `earlier.note` with `consistency.json` to the head (both E36 allow-list members; `--since` already writes them, `cli.rs:691-692`).

**Control rows.** `witness` (`unwitnessed_continue`), `witness_isolation` (`closed`) and `witness_refresh` (`closed`); each with its fault test and planted red in section 15.

## 7. Seam W4: offline mode and the air gap

**Air-gapped Hosts keep working with no witness.** With `audit_witnesses` absent (AD-15: absent means closed) no worker starts, no socket opens and `audit status` says `none_configured`. The air-gap build has no HTTP client for it (`crates/maos-bin/Cargo.toml:37`). Bundles verify exactly as in E36.

**Offline cosigning** (AD-10): (1) `maosctl audit witness export-request --witness <name> [--old N] [--out FILE]` writes the exact add-checkpoint request body (proof self-verified); `curl --data-binary @FILE` posts it from any networked machine. (2) The operator carries the 200 answer back. (3) `maosctl audit witness import --witness <name> --response FILE (--request FILE | --size N)` verifies each line against the configured keys of that witness and the stored note, attaches the valid ones and sets the pointer. It opens no socket and exists in every build. A 409 answer is refused with its size printed as the witness's claim and the command to regenerate the request. The import refuses another origin, size or key, a flipped bit, an empty file and an older response. Control `witness_import`, planted red "skip the signature check on import". The carried file crosses a gap: its authenticity is the signatures inside it, not the channel.

## 8. Seam W5: offline verification by verify.py

**What the auditor holds:** the bundle, the E36 trust file (v1, or v2 for ML-DSA) and optionally a tlog-policy file. The verifier stays standard-library-only Python 3.9, reads no network, no clock, no Host file and takes no key or policy from the bundle.

**New flags** (unfrozen): `--witness-policy FILE`, `--witnessed-after UNIX`, `--witness-checkpoint NOTE`, `--inclusion-proof FILE`. A path inside the bundle directory is `trust_inside_bundle` (`verify.py:1470-1481`).

**Policy (finding 12).** The C2SP tlog-policy grammar (https://c2sp.org/tlog-policy, 2026-12-25): `log`, `witness`, `group` (`all`, `any` or `k`) and `quorum` lines. Blank lines and `#` comments are accepted; separators are runs of spaces and tabs; names are opaque octet strings. A name may be a group member at most once across the whole policy. Refusals are `input_unreadable`: any other line, a repeated name, a name used before it is defined, `k` outside `1..n`, a key listed twice, a missing or doubled quorum. A `log` line whose key is not pinned in the trust file is **ignored**, so it cannot add a Host key. A witness key equal to a pinned trust-file key, or a witness named by the origin, is refused (finding 6). Limits 32 logs, 32 witnesses, 32 groups.

**Evaluation on the head.** For each note line whose name and hint match a policy witness key: check type and payload length; verify the signature; take the time from the line. A matching line that fails is `witness_signature`; a line matching no policy key is ignored. Then the quorum.

| Case | Text printed | Verdict |
|---|---|---|
| No `--witness-policy` | `not externally witnessed` (E36's text) | unchanged; the fixture is untouched |
| Policy with `quorum none` | `not externally witnessed (the policy requires none)` | unchanged exit |
| Quorum met | `externally witnessed: quorum Q met by W1, W2; cosignature times as signed by the witnesses (a claim)`, and without `--witnessed-after` the line adds that a quorum shows a witness saw this head at some time, not that it is current | exit as the rest of the run |
| Quorum not met | the witnesses that signed and those that did not | `witness_quorum`, exit 1 |
| Met only by lines older than `--witnessed-after` | the times and the bound | `witness_stale`, exit 1 |

JSON adds `witness`, `witnesses`, `witnessed_through`, `witness_policy_sha256`, `witness_checkpoint` and `required_algorithms`, additive and never compared by an E36 expected file. When the bundle ships `earlier.note` and `consistency.json`, the policy is evaluated on that note too and `witnessed_through` reports the larger covered size; the head's verdict never improves because an earlier head was witnessed.

**ML-DSA in the verifier.** FIPS 204 `ML-DSA.Verify` for ML-DSA-44 written from the standard with `hashlib.shake_128` and `shake_256`, independently of the Rust crate (E36's independence gate forbids shared source), checked against NIST ACVP `ML-DSA-sigVer-FIPS204` vectors (https://github.com/usnistgov/ACVP-Server/tree/master/gen-val/json-files/ML-DSA-sigVer-FIPS204, 2026-12-25) and torchwood-captured lines. Its speed is not known (an inference of tens to a few hundred milliseconds per signature); 37.7 measures and fails above 2 s per signature on Python 3.9.

**Why E36's fixture passes unchanged.** No new class, flag or text is reachable without a new flag or a v2 trust file; the shared cases take the old path; E36's expected files compare five keys the new code leaves alone. Story 37.0 makes that a gate (digest pinned, every case run under Python 3.9 and 3.12, the E36 verifier at its exit commit run over E37's shared cases including cosigned bundles).

## 9. Seam W6: the truncated tail

**Definition.** A log presented as ending at size `H` after a witness the auditor trusts cosigned a size `W > H`, or after the Host cut its log back to an older head.

**The case the review found first (finding 1): a log cut back to a head it had witnessed.** The head `H` was cosigned long ago; the log then grew to `W` and was cosigned; the Host is rewound or restored to `H` and appends nothing. A forced head is a no-op (`cycle.rs:424-431`), the stored note keeps its old cosignature, and the quorum is met with exit 0. The worker has nothing unsubmitted, so nothing is ever reported. Three controls answer it:

1. **Export refresh** (section 6): the witness holds `W > H` and refuses `H` (400, or 409 with its claim); no fresh line arrives, the summary says so, the old line keeps its old time. With a verified `cosigned_size` above the head the Host does not even POST: `behind_witness`.
2. **`--witnessed-after UNIX`**: the auditor's freshness bound turns the old line into `witness_stale`.
3. **Fixture case and planted red** `cut_back_to_witnessed_head_no_new_append`: without the flag the verifier says "met" and prints that a quorum shows only that a witness saw this head at some time; with it, `witness_stale`; the planted red is a refresh that rewrites the old line with a new time, which the `witness_refresh` test catches.

**The OKR-2 test (finding 2).** A witness-served note may not exist: the monitoring GET is a SHOULD in v1.1.0 only, `litewitness` does not serve it, and the TrustFabric witnesses speak v0.1.0. The planted OKR-2 test is therefore: *a Host cut back to a witnessed head is refused by the real reference witness at export and its bundle fails the auditor's policy (`witness_stale` with the flag, otherwise the refusal in the export summary and `witness_quorum` once the head has no line).* A Host-held larger note is already caught by E36's `--consistent-with` (`verify.py:2061-2064`).

**`--witness-checkpoint` (finding 7).** A note obtained outside the bundle (a witness that serves the monitoring GET, a later bundle, a Host-held note). `truncated_tail` is raised when its **Host signature** passes the trust file's head policy and its size is above the head; the quorum on it is reported apart (`met`, `not_met`, `not_checked`) and is not a condition, so stripping the cosignature lines hides nothing. Equal size and root is consistent; equal size, other root is `inconsistent_head`; a smaller note needs `consistency.json` for `W` to `H` as in E36. There is no separate proof flag.

**Host side.** `behind_witness` on a verified size; `claims_ahead` on a 409 above the head, printed as the witness's claim; `conflict` on a second 409, a second 422 or an `Abandoned` size. The Host keeps appending and signing in every state.

**Resume guard (in 37.3).** `maosctl audit resume` abandons heads above a size (E36). If a verified `cosigned_size` lies above the resumed size, the abandoned head is the fork a witness exists to catch and the origin cannot be witnessed again: `resume` refuses unless `--abandon-witnessed` names it, then says so and recommends `new-origin`. Control `witnessed_tail`.

**Not detected, stated.** Rows after the last cosigned head (the interval plus any outage); a cut made before any witness saw the rows; a witness never asked; a quorum that signs a fork; a cut-back head shown to an auditor who gives no `--witnessed-after` and no larger note.

## 10. Seam A1: the algorithm set

**Second algorithm.** ML-DSA-44, FIPS 204 (https://csrc.nist.gov/pubs/fips/204/final).

| Candidate | Post-quantum | C2SP note type | Verdict |
|---|---|---|---|
| ML-DSA-44 | yes (NIST category 2) | `0x06` (signed-note v1.1.0, https://c2sp.org/signed-note@v1.1.0); tlog-checkpoint and tlog-witness say it SHOULD be used | **Chosen** |
| ECDSA P-256 | no | `0x02`, "as implemented by transparency-dev/witness" only | Rejected |
| ML-DSA-65, ML-DSA-87 | yes | none | Rejected: no note type; larger (ML-DSA-65 signature 3,309 bytes, research report ref. [279]) |
| SLH-DSA | yes | none | Rejected |
| Composite ML-DSA with Ed25519 | yes | none | Rejected for notes: two lines plus a required-algorithms rule give the same assurance |
| Ed448 | no | none | Rejected |

Sizes: public key 1,312 bytes (C2SP text), signature 2,420 bytes (FIPS 204; torchwood's `MLDSA44SignatureSize`).

**Library** (versions and dates from crates.io, 2026-12-25; "in `Cargo.lock`" from the 36.6 lock file):

| Crate | Version | Licence | In `Cargo.lock` | Would add | Advisories |
|---|---|---|---|---|---|
| [`ml-dsa`](https://crates.io/crates/ml-dsa) | 0.1.3 (2026-12-09) | Apache-2.0 OR MIT | no | `module-lattice` 0.2.7 (Apache-2.0 OR MIT), `shake` 0.1.0 (MIT OR Apache-2.0), `ctutils` 0.4.5 to 0.4.7 or later | RUSTSEC-2025-0144, GHSA-5x2r-hc65-25f9, GHSA-h37v-hp6w-2pp8; all patched before 0.1.0 |
| [`fips204`](https://crates.io/crates/fips204) | 0.5.2 (2026-12-20) | MIT OR Apache-2.0 | no | `rand_core` 0.6.4 beside 0.9.5 and 0.10.1 (`deny.toml:55`: a skip entry) | RUSTSEC-2026-0682, RUSTSEC-2026-0707; patched in 0.5.2, the latest |
| [`libcrux-ml-dsa`](https://crates.io/crates/libcrux-ml-dsa) | 0.0.13 (2026-12-09) | Apache-2.0 | no | not read | RUSTSEC-2025-0133, 2026-0076, 2026-0077, 2026-0125, 2026-0126; patched by 0.0.9 |
| [`aws-lc-rs`](https://crates.io/crates/aws-lc-rs) | 1.20.0 (2026-12-12) | ISC AND (Apache-2.0 OR ISC) | no | a C library build (`aws-lc-sys`) | not queried |

The advisory pages RUSTSEC-2025-0144, 2026-0682, 2026-0707, 2026-0077 and 2026-0125 were opened at https://rustsec.org/advisories/ and the rest came from one OSV query per crate (https://api.osv.dev/v1/query). The recommendation (OD-3 A) is `ml-dsa` pinned `=0.1.3`, in `maos-audit` only, verification only: `maos-tlog` stays pure and `maos-iac` verifies cosignatures through an injected trait. The compensation for "never independently audited" is two other implementations on every vector.

**Verify first, sign later.** Story 37.2 adds `Algorithm::MlDsa44` for verification, `key_id` over the raw key, the 4,840-hex entry signature, `required_algorithms`, the reading of the v2 trust file and the v2 manifest, and `0x06` line verification for the workers. Story 37.7 is the same in `verify.py`. Story 37.11 (deferrable) adds the Host's side: an ML-DSA seed derived from the audit seed by HKDF-SHA-256 with info `maos.evidence.mldsa44.v1` (heads) and `maos.manifest.mldsa44.v1` (manifests and audit bundles; a note key never signs a manifest, E36 `evidence_subkey.cross_use`), signing, the v2 writers, the trust-file writer and the refusal to publish a head that lacks a required algorithm. Contexts: empty for C2SP notes, `maos.audit-signature.v2` for manifests.

**Trust file v2** (`maos.verifier-trust.v2`): the five v1 keys plus `required_algorithms`; `accept_algorithms` may name `ML-DSA-44`; keys of type `0x06` are accepted; v1 files load unchanged; an E36 verifier refuses a v2 file as `input_unreadable`. **Audit schema v2** (`maos.audit-segment.v2`, `maos.audit-bundle.v2`): a `signatures` list and no `signature_block`, the E36 projection with the schema string changed; read in 37.2 and 37.7, written only in 37.11 (`schemas/audit-bundle.schema.json`, `crates/maos-audit/src/sealed_export.rs:257`). An E36 verifier reads a v2 manifest as no v1 manifest (`expiry_unrecorded`) and the E36 Rust command refuses a foreign algorithm: both fail closed.

**Export control.** `REQUIRED_CRYPTO_PRIMITIVES` and the ECCN document name ML-DSA-44 and the crate in 37.2 (`xtask/src/check_export_control.rs:39-46`); the gate claims no determination.

## 11. Seam A2: downgrade refusal

| Attack | Control | Outcome |
|---|---|---|
| Strip the ML-DSA line from a head and re-issue the index | Trust v2 `required_algorithms` | `policy_downgrade`, exit 1 (E36's order of classes is kept; applies only when E36's head policy passed) |
| Leave `required_algorithms` empty | The v2 writer fills it with the algorithms the Host signs with; the verifier prints the list and warns "downgrade protection is off" when it is empty (finding 5) | visible, not silent |
| Present only a weaker algorithm | `accept_algorithms` excludes it | `policy_algorithm` |
| Lower the threshold or the list inside the bundle | Keys and policy come from the auditor only | not possible |
| Confuse algorithms between lines | id4 includes the type byte; the pinned key's algorithm picks the grammar and message; an entry's algorithm must equal the pinned key's | invalid entry |
| An old verifier ignores the new line | Intended; an auditor who needs the PQ guarantee uses a verifier and trust file that require it | disclosed |
| The Host publishes a head without a required algorithm | 37.11: publish only when every `audit_required_algorithms` algorithm signed | `checkpoint_algorithm_required`, no head advances |
| Forge one of a witness's two signatures | The policy groups both keys with `all` | the group fails |
| A Host presented as its own witness | Boot and verifier refuse a witness key equal to a Host key or named by the origin (finding 6) | refused |

Control `signature_algorithm_policy` (`closed`, 37.11), planted red "count a missing required algorithm as satisfied".

## 12. Seam R1: inclusion-proof export

**Name and reading.** The PRD says "Receipt export in a format other tools read". The research report asks for signed hash-linked action records (refs. [178], [314]). What E37 builds is **an inclusion-proof export**: one logged row, its place in the signed tree and the checkpoint that covers it. It is not an agent receipt: the record in `extra` is MAOS-only and unauthenticated, and nothing is signed per action (AD-10). OD-5 recommends amending the PRD sentence. E36's own receipts (scrub, expiry, backfill, resume) are unchanged and not exported by this.

**Format.** `c2sp.org/tlog-proof@v1` (https://c2sp.org/tlog-proof): the format line, an optional `extra` line, `index <leaf index>`, the base64 inclusion proof, an empty line and the checkpoint note verbatim with every cosignature. Files end in `.tlog-proof`. `extra` holds one canonical JSON `maos.inclusion-record.v1` with the leaf index, the leaf hash and the row record exactly as E36's `rows.jsonl` writes it, so payload privacy is a bundle's. `verify.py --inclusion-proof` recomputes the leaf hash from the record by E36's rules, checks the inclusion proof (`verify_inclusion`, `verify.py:341`), the Host signature and the quorum. A generic tool verifies the signatures and that the leaf hash in `extra` is in the tree; binding that hash to the record needs the MAOS leaf rules: a stated limit.

**Which checkpoint.** The newest stored head larger than the leaf index that carries a verified witness line, else the newest head; the command says which. **Proof source** `inclusion_proof` (`proof.rs:63-99`) over the same node source as section 5.

**Third-party reader.** A pinned torchwood harness (CI only, OD-6) verifies one export and one cosigned checkpoint under a policy. That does not make E37 Excellent for OKR-2: the rows still need MAOS's leaf rules.

## 13. Cost: write latency and disk growth

**Latency.** Nothing is added to the append path: the row is written before delivery as today (I2) and the workers run on threads of their own. What a witness can still cost is writer contention: one small `IMMEDIATE` transaction per accepted response under the adapter's fair mutex and a proof read through the rotation gate for the registry read, once per witness per interval. The acceptance is E36's rule, unchanged (`docs/testing/e36-audit-baseline.md:231-296`): five counterbalanced pairs per load; allowed regression max(10%, the baseline's spread) per measure (append P50, P99, committed appends per second); median paired regression at most 10%; a run that beats the baseline beyond the allowed bound is no pass. Loads: `steady` (cycle every 10 s, witness interval 10 s, the worst case) and `backfill`. Witness conditions: about 1 ms, 2 s, never answering (timeout 15 s), refusing connections, **a name whose resolution never returns, a witness that answers 409 to every request, and two witnesses of which one is black-holed**. The baseline arm is E36's no-evidence-store build; the witness-off cycle is reported as information. The run is hours long and belongs to the machine of E36 OD-10, run by the operator or Main, never by the building agent and never in CI (37.9 builds the mode and stops there).

**Disk.** For default settings and an origin of 45 characters:

| Piece | Bytes |
|---|---|
| E36 note: three text lines, the blank line and one Ed25519 line (46 + 10 + 45 + 1 + 143) | about 245 |
| One Host ML-DSA-44 line (4 + 45 + 1 + 3,244 + 1), 37.11 only | 3,295 |
| One Ed25519 witness line, name of 48 characters (4 + 48 + 1 + 104 + 1) | 158 |
| One ML-DSA-44 witness line (4 + 48 + 1 + 3,244 + 1) | 3,298 |
| Row cost of a `tlog_checkpoint` row besides the note (`schema.rs:38` plus 8) | 56 |

At the default interval (60 s) a head is signed at most 1,440 times a day and witness lines are added on at most 288 of them (interval 300 s). With the Host's ML-DSA line on and one Ed25519 and one ML-DSA witness: 1,440 x (245 + 3,295) + 288 x (158 + 3,298) = 5.10 MB + 1.00 MB, about **6.1 MB a day**, and since checkpoints are kept in full for seven days (`prune.rs:18`) **about 43 MB** at rest, then about 7 KB a day. E36 alone: 1,440 x 245 = 0.35 MB a day and 2.5 MB. Witnesses on Ed25519 with the Host on Ed25519: 0.40 MB a day (this is the configuration without 37.11). At the minimum interval of 10 s with everything on: 8,640 x 3,540 + 8,640 x 3,456 = 60 MB a day and 420 MB held, which is why the witness interval is its own key. Heads are signed only when new leaves exist (`cycle.rs:424-431`), so an idle Host adds nothing. Against rows: E36 measured 612.5 bytes a row after rotation with the spike (`docs/testing/e36-audit-baseline.md:191`) and about 127 committed appends a second under load; at that rate a day is about 11 million rows, 6.7 GB, and 6.1 MB is 0.09%. At low append rates heads dominate: one row a minute is 0.9 MB of rows against up to 6.1 MB of heads. The acceptance has two lines: bytes per row after a forced rotation at most +2% against the witness-off cycle (a proposed threshold) and the closed-form bound above for every configured witness. Also recorded: resident memory during a backfill with a hung witness; threads added (one per witness).

## 14. Threats covered and not covered

Adversaries are E36's A1, A2, A3a, A3b, plus W (a malicious or wrong witness), N (a network attacker), Q (a forger who can break Ed25519 and not ML-DSA-44) and H (a Host presented as its own witness).

| Threat | Covered? | By what |
|---|---|---|
| A2 cuts the tail and re-signs a smaller head | **Yes**, below the last cosigned head | the witness refuses the Host's refresh; a Host-signed larger note gives `truncated_tail`; `behind_witness` |
| A2 cuts the log back to a head it had witnessed | **Yes, with a freshness bound or a refused refresh**; **no, for a quorum alone** | export refresh, `--witnessed-after`, `witness_stale` (section 9) |
| A2 forks at one size or rewrites below a witnessed head | **Yes** against an honest witness in the quorum | `inconsistent_head`; the witness refuses a second branch |
| A2 restores database and signer state together | **Partly**: detected when the pointer survived or the witness reports a larger size (as a claim) | `behind_witness`, `claims_ahead`, `conflict` |
| A witness's unsigned size | **Treated as a claim** | printed as the witness's claim; no pointer, pin or state of fact moves on it |
| Rows after the last cosigned head | **No** | stated |
| Cut before any witness saw the rows | **No** | stated |
| A quorum that signs a fork, or one witness that signs two forks | **No** | monitors and gossip, not built |
| Witness unreachable, slow, hostile or hung (a DNS hang, a 409 on every request, one black-holed witness of two) | **Covered as availability** | structure of section 6 |
| N modifies or replays a request or an answer | **Yes** | HTTPS through the factory; a cosignature binds origin, size, root and time; import refuses replays |
| A Host listed as its own witness | **Yes** | boot and verifier refuse it |
| Algorithm downgrade (A3a) | **Yes** when the auditor requires the algorithm and the list is not empty | section 11 |
| Q forges Ed25519 | **Partly**: heads and cosignatures when ML-DSA-44 is required; not receipts or the index | OD-2 |
| What a witness learns | **Disclosed**: origin, size, root, cadence; never rows, principals or payloads | the operator configures the witness; default is none |
| Freshness | **Only as the auditor's bound** (`--witnessed-after`); no clock in the verifier | |
| An old E36 verifier | **Passes** a Host-signed head with cosignature lines | intended |
| Compromised or retired witness key | **Operator action** on the auditor's policy | |
| Library bug in the ML-DSA crate | **Partly** | two other implementations on every vector; verify-only in this epic (OD-3) |
| A3b supplies the verifier or the policy | **Nothing holds** | as E36 |

## 15. Controls and failure modes

Each control adds its row to `docs/controls/failure-modes.toml` in its own story, with a fault test and a planted red (`contract.yaml` `controls`):

| Id | Mode | Story | Planted red |
|---|---|---|---|
| `witness` | `unwitnessed_continue` (the one recorded exception) | 37.4 | mark a head witnessed from a 200 whose line fails verification |
| `witness_isolation` | `closed` | 37.4 | one shared thread for all witnesses, or the request inside the cycle thread |
| `witness_refresh` | `closed` | 37.4 | an export that rewrites an old line with a new time, or sends a second parallel POST |
| `witness_import` | `closed` | 37.5 | skip the signature check on import |
| `witnessed_tail` | `closed` | 37.3 | let `resume` abandon a witnessed head silently, or delete the pin |
| `signature_algorithm_policy` | `closed` | 37.11 | count a missing required algorithm as satisfied |

Planted reds for the verifier and the golden set live in their stories: a cosignature over another size, a flipped bit, a Host-signed larger note with its cosignature lines stripped, a stale line under `--witnessed-after`, a stripped ML-DSA line under a requirement, a wrong leaf hash, a policy that names the Host's key as a witness, and a one-byte edit of the E36 fixture.

## 16. Stories and lanes

**Requirements.** The epic file carries none, so they are written here (EARS), one owner each; the stories cite them as `covers`.

- **E37-REQ-01 (37.0; INV-8, AD-12, INV-10):** Before any E37 code exists, the golden set `evidence-anchor-v1`, its expected verdicts, the Host scenario table and the pin of E36's fixture shall be committed together and frozen, and a changed digest without a new version shall fail; when the E37 verifier runs E36's fixture every case shall return its E36 verdict, and when E36's verifier at its exit commit reads an E37 bundle whose note carries cosignature lines it shall return the verdict it returns without them.
- **E37-REQ-02 (37.1):** When the Host builds or reads a witness exchange, the request body, the cosignature messages and the note lines shall equal the frozen vectors byte for byte for both signature types.
- **E37-REQ-03 (37.2; AD-2):** The signature object shall name ML-DSA-44 beside Ed25519 for verification, under a policy of accepted and required algorithms, and every vector shall agree with two other implementations.
- **E37-REQ-04 (37.3; AD-10):** When a witness holds an earlier size the Host shall build the consistency proof from it across rotation and expiry, never prune or expire away a size a witness holds, refuse to abandon a witnessed head silently, and charge every added byte to the rotation counter.
- **E37-REQ-05 (37.4; INV-5, AD-11):** When a witness is configured the Host shall obtain cosignatures off the append path, on a thread and a connection of its own per witness; when none can be obtained it shall keep appending and signing, mark the head not externally witnessed and never claim witnessing; an export shall refresh its head once and say what arrived.
- **E37-REQ-06 (37.5; INV-4, AD-10):** When a Host cannot reach a witness it shall write the exchange to a file and accept a carried answer only if it verifies against the configured key and the stored head; a Host with no witness shall behave exactly as in E36.
- **E37-REQ-07 (37.6; INV-4, OKR-2):** When an auditor supplies a witness policy the verifier shall verify cosignatures offline, report the witness status and honour a freshness bound the auditor gives; given a larger note signed by the Host it shall detect the truncated tail.
- **E37-REQ-08 (37.7; AD-2):** When a head or a cosignature is ML-DSA-44 the standalone verifier shall verify it from the standard library alone, and when the trust file requires an algorithm that no counted signature carries it shall refuse.
- **E37-REQ-09 (37.8; INV-4):** The Host shall export one logged row as a tlog-proof inclusion proof that the standalone verifier checks and an independent tool reads.
- **E37-REQ-10 (37.9; OKR-2):** With witnessing on, append latency and disk growth shall stay inside E36's rule, also under a hung name, a witness answering 409 forever and a black-holed witness among two.
- **E37-REQ-11 (37.10; OKR-2):** The release journey shall verify, on one tree against an independent witness, a cosigned bundle, an unwitnessed bundle, a log cut back to a witnessed head, a detected truncated tail and an inclusion proof, with E36's journey and fixture still green.
- **E37-REQ-12 (37.11; AD-2, AD-6):** When ML-DSA signing is configured the Host shall sign heads with it, write the v2 trust file and audit schemas with `required_algorithms` filled, and refuse to publish a head that lacks a required algorithm; when it is not configured it shall write E36's v1 bytes unchanged.

Table order is build order. Full text, acceptance and planted reds are in [tickets.toml](../tickets/tickets.toml).

| Story | What | After | Held before the ruling (all decided 2026-12-25) |
|---|---|---|---|
| 37.0 | Golden set, E36 pin and the fixture-unchanged gate, frozen before any code | 36.5 | OD-1, OD-2, OD-5, OD-8 |
| 37.1 | Witness wire codecs and cosignature messages (pure, offline) | 37.0 | |
| 37.2 | ML-DSA-44 verification in the signature object, the dependency, v2 reading | 37.0 | OD-2, OD-3, OD-4a |
| 37.3 | Witness table, retention pin, `answer_for`, the resume guard | 37.1, 36.4 | |
| 37.4 | Per-witness workers, states, export refresh, `behind`, `claims_ahead` and `conflict` | 37.3, 35.2, 36.3 | |
| 37.5 | Offline files and the air gap | 37.3 | |
| 37.6 | The verifier: policy, `--witnessed-after`, truncated tail | 37.0, 37.1 | |
| 37.7 | ML-DSA-44 in the verifier, trust v2, downgrade refusal | 37.6 | OD-2, OD-4a |
| 37.8 | Inclusion-proof export read by another tool | 37.6, 37.4 | OD-5, OD-6 |
| 37.9 | Cost harness: latency and disk with witnessing on, hostile conditions | 37.4 | |
| 37.10 | Release journey with the reference witness | 37.2, 37.4 to 37.9 | OD-1, OD-6 |
| 37.11 | **Deferrable.** Host ML-DSA-44 signing, v2 writers, trust-file writer | 37.2, 37.7, 37.3 | OD-2, OD-3, OD-4b |

**Order rules.** 37.0 commits first, with its gate, before any code story, and the gate is part of every later story's verify line. The verifier stories (37.6, 37.7) and the Host stories (37.3 to 37.5) share no file and can run beside each other; `verify.py`, `checkpoint.rs`, `export.rs`, `evidence_cycle.rs`, `host_config.rs` and `signature.rs` take dispatch only. A story that needs a type `0x06` key (37.4, 37.5) refuses such a key at boot until 37.2 has landed. The release journey waits on none of 37.11 and no invariant story. **37.4 is the largest story**; it is kept whole because its parts share the worker's single in-flight slot (findings 3 and 4), and its plan checkpoint splits it at the export refresh if it exceeds one agent's work.

**Epic dependencies.** E35's 35.2 (the witness is a new outbound path) and E36's checkpoint encoding and fixture; also E36's 36.3 (export), 36.4 (`--since`, `answer_for`) and 36.5 (the exit commit 37.0 pins). **Kernel.** Forecast 0 tokei for every story.

## 17. Not verified and unconfirmed

* The v0.1.0, v1.0.0 and v1.1.0 differences of tlog-witness are the reviewer's diff, not re-diffed here (37.0 records them).
* FIPS 204's default context being empty is an inference; torchwood uses none (37.0).
* The effect of the `ctutils` bump on other crates; that `cargo deny`, the dependency-closure check and the air-gap shape accept `ml-dsa`, `module-lattice` and `shake` (37.2). No build was run. `aws-lc-rs` advisories were not queried.
* ML-DSA-44 verification time in standard-library Python is an inference (37.7 measures).
* That `litewitness` runs in the CI image offline and which Go version it needs; torchwood's licence beyond the GitHub licence API's BSD-3-Clause (37.10).
* Whether any public witness accepts a MAOS origin and at what rate (OD-1; a person asks).
* The E36 exit commit 37.0 pins (36.5 records it).
* What the PRD means by "receipt" (OD-5).
* That the export's `cover` (`export.rs:1125-1140`) lets 37.4 refresh the head note between the force and the read without changing E36's frozen index rules (37.4 reads it; if not it stops and asks Main).
* Whether a `litewitness` leg fits the 20-minute hermetic journey budget (37.10).
* RFC 3161 and OpenTimestamps properties in section 4 are from general knowledge; both pages were opened, neither read in depth.
* The per-head proof build time on a large log and the rate a public witness tolerates are measured, not assumed, by 37.3 and OD-1.
* No benchmark, test or witness exchange was run for this design.

## 18. The independent review (FableAnchor) and what changed

| # | Finding | Taken | Where |
|---|---|---|---|
| 1 | A log cut back to a witnessed head reads as externally witnessed | Yes. Export refresh, `--witnessed-after`, `witness_stale`, control `witness_refresh`, fixture `cut_back_to_witnessed_head_no_new_append`, planted red. The quorum-alone case is stated as not caught | 6, 8, 9, 15 |
| 2 | The witness-served note may not exist | Yes. The OKR-2 test is the real witness refusing the cut Host; `--witness-checkpoint` stays for witnesses that serve the monitoring GET; the OD-1 premise is added | 3, 9 |
| 3 | `ahead`, `conflict` and `unprovable` rest on unsigned numbers | Yes. `cosigned_size` apart from `claimed_size`; proofs self-verified; export through the one slot; a second 409 is `conflict`; wording as a claim; states renamed; restore-then-append case added | 4, 5, 6 |
| 4 | A hung witness is not bounded and the proof read uses the cycle's locks | Yes. `Inner::TimedHttp`, one detached thread per witness, own read connection, DNS hang and 409 fault tests, bounded export wait; control `witness_isolation`; the v1.0.0 sentence "no lock held" is corrected | 1, 6, 15 |
| 5 | Downgrade refusal is off by default | Yes. The writer fills `required_algorithms`; the verifier prints it and warns on empty | 10, 11 |
| 6 | A Host can be its own witness | Yes. Boot and verifier refuse it | 8, 11 |
| 7 | `truncated_tail` needs the quorum on the supplied note | Yes. Raised on the Host signature alone; quorum reported apart; `--witness-proof` dropped | 9 |
| 8 | OD-4 B contradicts the story graph | Yes. Verification (37.2, 37.7) and signing (37.11) are separate; OD-4 splits | 3, 10, 16 |
| 9 | The witness table is per key | Yes. One row per witness with a key list | 5 |
| 10 | The proof-from-earlier-size finding is stale | Yes. Re-read in 36.6: `answer_for` uses `ExpiredNodes` (`since.rs:108-153`, `:144`); `proof_between` is dropped | 1, 5 |
| 11 | The unwitnessed mark and two states mislead | Yes. The mark is bound to the verifier output, the export summary and `audit status`; valid lines are kept on clock skew; `rate_limited` is a state | 6 |
| 12 | The policy reading and the line cap are off | Yes. Comments, tabs, opaque names, one group membership, unpinned `log` ignored, no 16-line cap | 8 |

**Where the architect differs, with evidence.** (a) Finding 1's smallest change says the export "always re-submits its head and replaces the line". Taken, but a re-submission cannot repair a cut-back log: once the witness holds `W > H` it refuses `H`, so the refresh fails by design and the old line stays. The control that actually catches the cut is the verifier's `--witnessed-after`; the refresh makes the failure visible in the export summary. The verifier without the flag still says "met" (stated, section 9). (b) Slice 37.4 is the largest of the review's eleven (workers, states, export refresh, three control rows, the outbound class and the host keys). I kept it whole as the review cut it, because the single in-flight slot ties the parts together, and I put the split point (at the export refresh) in the story's plan checkpoint rather than pre-splitting; if the operator prefers the safer shape it is a twelfth story, not a design change. (c) The review's slice 11 absorbs 37.10's CI run into the journey; the journey then carries a litewitness leg inside E36's 20-minute hermetic budget (E36 `n1_journey_ci`), which is unconfirmed; the budget is a risk, not a reason to separate the leg. (d) On OD-3 the review says the MSRV question closes; I accept it on its evidence (crates.io says 1.87 for 0.1.3, the 1.91+ badge is on master) and did not re-read the crate manifest. Where the review and I changed our minds (OD-2, OD-7, OD-8), v1.0.0 recommended otherwise and says so.
