---
title: "Epic 37 Anchor, algorithms and evidence tail — technical design"
template: arch-epic
version: 0.1.0
status: proposed
created: "2026-12-25"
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

Winston's design for [the epic](../epic-37-anchor-algorithms-and-evidence-tail.md); [contract.yaml](contract.yaml) holds the shapes and the stories are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-2, AD-6 and AD-10 (with AD-3, AD-11, AD-12 and AD-15) and E36's `maos.e36.seams` v1.6.1, whose frozen items E37 must leave as they are. **Nothing is built and no operator decision is taken here.** Eight operator decisions (OD-1 to OD-8, section 3) are open; each has options, evidence and a recommendation, and the stories that wait on it say so. Everything else is the architect's engineering decision inside the spine, with its reason (section 2), and can be reversed by the operator without touching a frozen E36 byte.

Code was read in the read-only worktree `/mnt/build/wt/36.2B2` (E36 story 36.2-B2) and in `tools/verify-evidence/verify.py` on 2026-12-25; paths with no prefix are relative to the worktree. Every outside fact carries its link and the date it was read. Section 17 lists what could not be confirmed. No build, test, benchmark or witness exchange was run for this design.

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| The checkpoint note | `assemble_note` writes the origin, size and root lines, an empty line and one signature line per Ed25519 key: `base64(id4 || signature64)`, a 68-byte payload (`crates/maos-tlog/src/note.rs:90-122`, payload at `:113`). The id4 hint is `SHA-256(origin || 0x0A || 0x01 || key)[:4]`, with the signature type constant at `:23` and `key_hint` at `:79-86`. The key name is the origin. | The note is already a C2SP checkpoint (tlog-checkpoint v1.1.0) and the Host's key is already a vkey of type `0x01` named by the origin, which is what a witness needs to be configured with. No change to the Host's own line is needed for witnessing. |
| Other signature lines are ignored | E36's verifier counts a line only when its name and hint match a pinned key with use `checkpoint`; every other line is ignored, "a witness cosignature from E37 on" (`contract.yaml:245` of E36). The Python verifier does it in `head_policy` (`verify.py:677-709`); the Rust reader accepts any line of five bytes or more and skips the rest (`crates/maos-audit/src/note.rs:250-300`). The fixture holds `note_unknown_signer_line_ignored` (E36 `contract.yaml:692`). | A cosigned note is a valid E36 note. An E36 verifier reads a cosigned bundle and reports it as before. This is why no bundle schema bump is needed (section 2). |
| The witness text is frozen | The index's `witness` list must name the notes in `files` and each status must be the string `not externally witnessed`; any other value is `format` (`verify.py:1561-1568`; E36 `contract.yaml:392`, `:246`). `build_verdict` and `report_text` print the same constant (`verify.py:2150`, `:2184`). | The index stays as it is. The verifier derives the real status; the index text is never a claim of witnessing. |
| The trust file is closed to anything but Ed25519 | `load_trust` refuses a top-level key outside five, and an `accept_algorithms` name that is not `Ed25519` (`verify.py:554-575`, the key check at `:559`, the name check at `:569`); a vkey of another type loads and never verifies (`:595-600`). The Rust algorithm enum has one member (`crates/maos-audit/src/signature.rs:39-62`), `key_id` takes 32 bytes (`:204-212`), an entry's signature is 128 hex characters (`:390-397`), and `SignaturePolicy` holds `accept_algorithms` and `required_signatures` (`:573-660`). | A second algorithm needs a new trust schema id (v2) and a policy field for "this algorithm must be present". It cannot be added to v1 without breaking the frozen loader. |
| No ML-DSA anywhere | `grep -l "ML-DSA\|MlDsa" crates` returns nothing; `Cargo.lock` has no `ml-dsa`, `fips204`, `libcrux` or `aws-lc`; it has `ring` 0.17.14 (`Cargo.lock:4395`), `ed25519-dalek` 3.0.0 (`:1291`), `sha3` 0.10.9 (`:4791`), `signature` 3.0.0 (`:4842`), `hybrid-array` 0.4.12 (`:1916`). | A new dependency is needed and needs a ruling (OD-3). |
| The signer is Ed25519-shaped | `KeySignature` holds a 32-byte key and a 64-byte signature (`crates/maos-tlog/src/signer.rs:20-23`); the `Signer` trait returns a list of them (`:36-47`). Signing happens "outside every lock" (`crates/maos-tlog/src/cycle.rs:437-441`). | The trait generalises to an algorithm-tagged byte vector; the Ed25519 call sites must stay byte-identical so the E36 fixture bytes do not move. |
| The head is stored, then signer state | `publish_head` inserts the `tlog_checkpoint` row and updates `tlog_state` in one transaction (`cycle.rs:463-475`), then writes the signer file (`:476-486`). Nothing is called after it. | The witness hook sits after a head is stored and never inside this function. |
| Checkpoint retention | `prune_checkpoints` keeps every checkpoint for seven days, then the last one of each UTC day, and deletes the rest (`crates/maos-tlog/src/prune.rs:18-49`). Expiry stores exact tiles only for checkpoint sizes retained at the time inside the range (`crates/maos-tlog/src/expiry.rs:413-441`). | A size a witness holds can be pruned while the witness still holds it. The proof from that size is then not buildable. Section 5 pins it. |
| A proof from an earlier size | `since::answer` builds the consistency proof with `StoreNodes` (`crates/maos-tlog/src/since.rs:91-146`, the call at `:129`). `StoreNodes` reads completed 1,024-leaf blocks from `tlog_node` and the leaves of partial blocks from rows (`crates/maos-tlog/src/store.rs:266-311`). The row source answers `Corrupt` for a row that left the log (`crates/maos-tlog/src/leaves.rs:149`). `ExpiredNodes`, which knows the tiles, exists (`expiry.rs:361-410`); no production code in `maos-iac`, `maos-bin`, `maos-cli` or `maos-audit` uses it, only `crates/maos-iac/src/adapter/transparency_log/tests/expiry_tests/proof.rs` and `crates/maos-bin/tests/expiry_evidence_36_2b2.rs` do (grep, 2026-12-25). | **Finding.** A proof from an old size that lies inside an expired block cannot be built by the code `evidence_since` calls today (`crates/maos-iac/src/adapter/transparency_log/checkpoint.rs:1214-1224`). Story 37.3 must use `ExpiredNodes`; if 36.4 already does, it reuses it. |
| What a proof read costs | `AdapterRows::rows_between` calls `read_range` (`checkpoint.rs:378-398`), which takes the rotation gate while it reads the registry (`:491`) and reads on the cycle's own read connection (`:460-475`). | The witness worker must call it with no gate, no erasure flock and no adapter mutex held, as `force_checkpoint` already demands (its doc at `:945-949`). |
| Forced heads | A forced checkpoint is signed at export, scrub completion, expiry and `maosctl audit checkpoint` (E36 `contract.yaml` `tree_store.cycle.forced_at`); `force_checkpoint` is `checkpoint.rs:950`. | An export always makes a fresh, so far unwitnessed, head. The export has to wait briefly for the witnesses (section 6) or every export would fail an auditor's quorum. |
| The failure row | `try_journal` writes one telemetry row per episode and survives a full disk (`checkpoint.rs:890-904`); `note_failure` keeps the episode (`:852-888`). | The witness reuses the pattern for `witness.unreachable` and `witness.recovered`. |
| The cycle task | `run_checkpoint_loop` is a blocking thread started by `spawn_evidence_cycle` (`crates/maos-bin/src/evidence_cycle.rs:64`, `spawn_with` `:118`, `start_task` `:131`); `run_cycle` is `checkpoint.rs:807`. | The worker is a second thread beside it. A slow witness cannot delay a head. |
| The outbound seam | Outbound classes are the enum at `crates/maos-domain/src/outbound_declaration.rs:27-44` (twelve names, `ALL: [Self; 12]`); `witness` is not one. `PolicedIo::http_post_exchange` returns a non-2xx status and body as data and refuses a 3xx (`crates/maos-domain/src/outbound.rs:685-700`); the kernel adapter caps the body (`crates/maos-kernel-core/src/io/mod.rs:218-252`). `http_post` collapses a non-2xx into an error (`outbound.rs:672`). | The witness class is added; the worker uses `http_post_exchange` only, because the 409 answer carries the size it needs. Plain http works only to a declared literal loopback address (E35 `outbound.declaration.plain_http`), which is also the shape of a CI test witness. |
| Byte accounting | Every evidence row and byte is charged to `tlog_state.store_bytes` in its own transaction (`crates/maos-tlog/src/store.rs:25-58`); the rotation trigger reads that counter. A `tlog_checkpoint` row costs 48 column bytes plus the note and 8 overhead (`crates/maos-tlog/src/schema.rs:38`). `TABLES` has eleven names (`schema.rs:13-25`). | A note that grows by appended lines must charge the added bytes, or the page-count rotation trigger reads them as live data. A twelfth table needs the list and `create_tables` to follow. |
| No witness control row | `docs/controls/failure-modes.toml` has no `witness` row (grep, 2026-12-25), although its header names the one permitted exception (`:9-10`) and E35's contract allows `unwitnessed_continue` only on the id `witness` (E35 `contract.yaml:23-55`). | 37.4 adds the row with its ruling and a fault test. |
| The air-gap shape | `air-gap = []` compiles out networking (`crates/maos-bin/Cargo.toml:37`); `online-adapters` carries the HTTP stack (`:36`). | The worker lives behind the network shape; offline commands exist in every shape (section 7). |
| Export control gate | `REQUIRED_CRYPTO_PRIMITIVES` names six primitives, `Ed25519` among them (`xtask/src/check_export_control.rs:39-46`). The spine says there was "no new primitive before E37, so no check_export_control change before then" (AD-2, Why). | ML-DSA-44 and its crate are added to the gate and to `docs/compliance/eccn-classification.md` in the story that adds the dependency. |
| Dependency hygiene | `multiple-versions = "deny"` (`deny.toml:55`). The licence allow-list already holds MIT and Apache-2.0 (`deny.toml:[licenses]`). | A library that pulls a second `rand_core` needs a skip entry; one that does not, does not. |
| I1 witness gap | After a mediation failure `worker_spawn` proceeds under host-grant authority unless the call is a `--parallel` admission or a remote-requested spawn (`crates/maos-bin/src/worker_spawn.rs:902-912`, `:1740-1779`); `docs/invariants/I1.md` names that as the witness strengthening owed. | Story 37.14, with OD-7. |

## 2. Decisions made here

These are the architect's decisions inside the spine. Each can be changed without a frozen E36 byte. None is an operator ruling.

| Decision | Reason |
|---|---|
| **The witness protocol is C2SP tlog-witness v1.1.0**, cosignatures per tlog-cosignature v1.1.0, notes per signed-note v1.1.0 and tlog-checkpoint v1.1.0 (section 4). | The spine already says "C2SP checkpoint and witness format" (AD-10, PRD seams table), E36's note is already that format, and it is the only protocol with several independent implementations and a community network. |
| **Cosignatures ride as extra signature lines of the stored checkpoint note.** No new bundle member, no `maos.evidence-bundle.v2`. | An E36 verifier ignores them (section 1), so E36's fixture, the verifier and issued evidence are untouched, and the spine rule that E37 "must verify E36's fixture unchanged" holds by construction. |
| **The trust policy for witnesses is a C2SP tlog-policy file read through a new flag**, not new fields of the E36 trust file. | The trust file's top-level keys are exactly five and frozen (`verify.py:559`); tlog-policy is the standard way to say "k of these witnesses", and an auditor can reuse a policy file written for another log. |
| **The witness call runs on a thread of its own** and holds no gate, no flock, no adapter mutex and no transaction across a request. | AD-10 keeps witness work off the hot path; E36 already signs "outside every lock" (`cycle.rs:437`). The answer to "what happens when the witness hangs" is then a property of the structure, not of a timeout alone. |
| **Only the newest stored head is submitted, at most once per interval per witness** (default 300 s, range 10 to 86400). | The witness needs the latest state only; the proof covers every head in between. A short interval multiplies witness load and note bytes (section 13); public witnesses ask each log to state a rate (https://witness-network.org/participate/). The default is a planning constant, not measured. |
| **A conflicting or larger witness is a state, not an outage.** 409 with a size above the head is `ahead`; a second 422 is `conflict`; 403, 404 and 400 are `rejected`. Appends and head signing go on in every state. | A rollback or a fork is information, not unavailability, and reporting it as "unreachable" would hide the one case the epic exists to catch. Blocking appends on a witness's word would let a witness stop the Host, which INV-5 and the operator's 2026-12-18 ruling forbid. |
| **The last witnessed and the last sent size of each witness are pinned against checkpoint pruning and kept among the sizes an expiry stores tiles for.** | Without it a witness can hold a size the Host can no longer prove from (section 5). |
| **ML-DSA-44 is the second algorithm**, as signed-note type `0x06` for the Host's own line and for witnesses, and as an `ML-DSA-44` entry in the AD-2 signature list. | Section 10. |
| **Receipts and the bundle index stay Ed25519.** | AD-2 signs "checkpoints and manifests, never rows"; receipts and the index are E36's evidence-subkey objects and signing them with a 2,420-byte signature buys nothing until the operator asks (OD-2 names the consequence). |
| **Heads are signed with ML-DSA-44 only when the Host is configured to**, and artifacts are written in the v2 schemas only then. | A default Host writes E36's v1 bytes, so the release cost of the second algorithm is code, and OD-4 can say no without touching the witness work. |
| **Downgrade is refused by a required-algorithms field**, in the trust file (v2) and in the Host's policy, and by grouping a witness's two keys with `all` in the witness policy (section 11). | A count of valid signatures cannot say "one of them must be post-quantum". |
| **Receipt export is a per-row C2SP `tlog-proof`** (section 12), pending OD-5. | It reuses the checkpoint and cosignatures, needs no per-row signature (AD-10) and is not a MAOS-only format (PRD "Never"). |
| **E36's `--consistent-with` outcome for a larger supplied head stays `inconsistent_head`.** The new class `truncated_tail` is reachable only through `--witness-checkpoint`. | The E36 fixture holds that case (`earlier_size_larger`, `verify.py:2061-2064`); reclassifying it would change a frozen verdict. |
| **No Host key for the witness backoff.** It is a constant of the worker. | No other value was measured; E36 made the backfill gap a constant for the same reason (E36 `tree_store.cycle.window_gap.backfill`). |
| **The three invariant witness gaps (I1, I2, I4) are three stories apart from the anchor lane.** | The PRD lists them under E37 and the sizing note says their depth is unknown ("may be a bin-only or a kernel fix"); they share no code with the anchor and can be scheduled apart (OD-8). |

## 3. Operator decisions

All open. "Holds" names the stories that cannot start (or, for 37.0, cannot freeze the golden set) before the decision. A recommendation is the architect's, not a ruling.

| ID | Question | Options and consequence | Evidence | Recommendation | Holds |
|---|---|---|---|---|---|
| **OD-1** (PRD OQ-10, first half) | Which witness to test against, and who runs it? | **A.** CI runs a pinned reference witness (`litewitness`, Go, BSD-3-Clause) for every automated test, and one recorded interop run against a witness on the witness-network testing or staging list; the production witness is named by the operator in configuration, no default. **B.** Only a public witness: no deterministic CI, and the page says testing witnesses "come and go". **C.** The operator runs their own witness (litewitness on another host) as the production witness; a variant of A for production, not a test plan. **D.** A witness written in this repository for tests only: shares our reading of the spec, so it cannot find a misreading. | There is no production witness list yet: "Production: Not available yet" (https://witness-network.org/witness-tables/, read 2026-12-25); seven staging operators and nine testing ones are listed there. TrustFabric's staging witness `ring-any-bells` publishes both an Ed25519 and an ML-DSA-44 key and its dev witness is Ed25519 only (https://transparency.dev/witnesses/, 2026-12-25), and its page says best effort. `litewitness` serves Ed25519 and ML-DSA-44 keys and is backed by SQLite (https://github.com/FiloSottile/torchwood/blob/main/cmd/litewitness/README.md, 2026-12-25). Joining the network is by email to a human-read list and "the maintainers may ignore requests from AI agents" (https://witness-network.org/participate/), so a person must send it. A witness sees the origin (it holds the log id), the size, the root and the cadence. | **A**, with C as the stated production shape. It gives a deterministic, independent oracle in CI and one honest claim of interop with a public witness, and leaves the choice of production witness (and what it may learn) to the operator. | 37.0 (the transcript cases), 37.10 |
| **OD-2** (PRD OQ-10, second half) | Is ML-DSA-44 required on day one? | **A.** Yes for verification everywhere (the standalone verifier and Rust) and as opt-in signing of heads; receipts and the index stay Ed25519. **B.** Ed25519 only now; the algorithm set is a set of one and the epic's outcome "signatures name their algorithm from a set" is only half true. **C.** ML-DSA-44 only for witnesses (type `0x06` cosignatures), the Host stays Ed25519. | PRD OKR-2 Good does not need it; AD-2 says E37 adds ML-DSA-44 verification and opt-in signing; tlog-witness says witnesses SHOULD use ML-DSA-44 (https://c2sp.org/tlog-witness@v1.1.0) and a staging witness already offers it. Pure-Python verification needs about 300 lines over `hashlib.shake_*` (an inference: not written). Consequence of A: receipts and the index remain forgeable by a quantum-capable adversary (stated in section 14). | **A.** B leaves the witness unable to be verified the day a witness drops Ed25519. | 37.0, 37.7, 37.8, 37.9 |
| **OD-3** | New dependency: an ML-DSA-44 library (the spine requires a ruling before the story that adds it). | **A.** RustCrypto `ml-dsa` 0.1.3, Apache-2.0 OR MIT. **B.** `fips204` 0.5.2, MIT OR Apache-2.0, pulls `rand_core` 0.6.4 beside the 0.9.5 and 0.10.1 already locked, so a `deny.toml` skip. **C.** `libcrux-ml-dsa` 0.0.13, Apache-2.0, pre-0.1. **D.** `aws-lc-rs` 1.20.0, a C library build, heavy for the air-gap shape. See `contract.yaml` `algorithm_set.library` for versions, dates and what is already in `Cargo.lock`. | crates.io metadata read 2026-12-25 (links in the contract). `ml-dsa`'s README says "has never been independently audited" and shows MSRV 1.91+ while crates.io says 1.87 and the workspace is 1.88 on toolchain 1.100.0. `ml-dsa` needs `module-lattice` and `shake` (new) and `ctutils` at 0.4.7 or later (the lock has 0.4.5, `Cargo.lock:1064`). | **A**, behind `maos-audit` only, with the same vectors run through a second implementation (the pure-Python verifier and torchwood) as the compensation for no audit. | 37.8, 37.9 |
| **OD-4** (spine SQ-3, PRD OQ-12) | Does v1.2.0 carry the audit schema v2 and ML-DSA signing? | **A.** Yes, opt-in: a Host that leaves ML-DSA signing off writes today's v1 bytes. **B.** No: stories 37.8 and 37.9 move to the next minor; the witness lane (Ed25519 and `0x06` verification) is unaffected. | AD-6 puts the audit v2 schemas in E37 inside v1.2.0 and SQ-3 asks the operator to confirm. | **A.** | 37.9 |
| **OD-5** | What "receipt export" means and which format. | **A.** One logged action as a per-row C2SP `tlog-proof` carrying the row record and its leaf hash in the `extra` line with the cosigned checkpoint. **B.** The Agent Receipts protocol (Obsigna, Apache-2.0): per-action signed JSON, hash-chained. **C.** The IETF individual draft `draft-sahu-agent-action-receipts-01`: per-record signed, hash-chained. **D.** SCITT COSE receipts. | The PRD says "map to the Agent Receipts protocol or the IETF individual draft; no MAOS-only format" (solution design line 150) and "Never: a MAOS-only receipt format". B and C both need a signature per action; AD-10 says rows are not signed (it could be done at export time, then it would be a fresh Host statement that is not what the tree commits to). C is "not endorsed by the IETF", expires 2 June 2027 (https://datatracker.ietf.org/doc/draft-sahu-agent-action-receipts/, 2026-12-25); B is a small project whose SDKs share one author by its own statement (https://github.com/agent-receipts/obsigna, 2026-12-25). A uses the format the witnesses' ecosystem already reads (https://c2sp.org/tlog-proof, untagged, last changed 2026-11-11) and torchwood implements `FormatProof` and `VerifyProof` (https://github.com/FiloSottile/torchwood/blob/main/spicy.go). D needs CBOR and COSE in a verifier that is standard-library only. The architect's reading of "receipt" as one logged action is not defined in the PRD. | **A.** B or C can be added as a second export later if a consumer asks; neither fits "rows are not signed" without a Host statement made at export. | 37.0, 37.11 |
| **OD-6** | May CI use Go and `filippo.io/torchwood` (BSD-3-Clause) as development tooling: the reference witness and an independent reader of checkpoints and receipts? | **A.** Yes, for 37.10 and 37.11 only; never linked into a shipped binary; pinned by module hash; digest, licence and an offline run recorded by the story. **B.** No: the witness tests use only an in-repo witness (option D of OD-1) and "another tool reads it" is not shown by an outside tool. | Same pattern as E43 OD-4 (TLC for one story). torchwood's licence read 2026-12-25 (GitHub API: BSD-3-Clause). Whether a Go toolchain is available offline in the CI image is not verified. | **A.** | 37.10, 37.11 |
| **OD-7** | I1 witness gap: what a Worker launch does after kernel mediation refuses. | **A.** Refuse the spawn in every path except the recorded absent `proc.exec` grant (already the rule for the two named paths, `worker_spawn.rs:902-912`); prove it by a property test over the launch boundary and write the exception down as a claim boundary. **B.** Keep host-grant authority as the documented exception; the invariant stays `asserted` with the gap named. | The code proceeds "under AC5 host-grant authority" after a refused mediation on the local path (`worker_spawn.rs:1771-1774`); the same code refuses on a fleet admission and a remote spawn (`:1755-1763`). `docs/invariants/I1.md` names the gap as owed. A changes the behaviour of local `maos run` when mediation fails. | **A**, if the operator accepts the local-run change; otherwise B and the story only strengthens the witness. | 37.14 |
| **OD-8** (PRD OQ-16) | Is the slice count right? | **A.** Eighteen stories, 37.0 to 37.17, three of them the I1, I2 and I4 gaps. **B.** Move the three gaps out of E37 into the invariant ledger track (fifteen stories). | The PRD sizes E37 at about 10; E43 was cut at 16 against 15. The anchor lane alone is 12 stories; the algorithm lane shares two of them. | **A.** The invariant stories are independent and can be scheduled apart. | 37.0 |

## 4. Seam W1: the witness protocol

**Alternatives.** What an outside anchor can do for a log is to (1) refuse to cosign a head that is not an append of what it saw (fork and rollback detection), and (2) timestamp. Only the first answers a truncated tail.

| Option | Detects fork and rollback | Offline check by a verifier with no network and standard library only | Cost and exposure | Verdict |
|---|---|---|---|---|
| **C2SP tlog-witness v1.1.0** with tlog-cosignature v1.1.0 (https://c2sp.org/tlog-witness@v1.1.0) | Yes: the witness checks an RFC 6962 consistency proof against the latest head it cosigned, per origin, and answers 409 or 422 otherwise | Yes: cosignature lines verify with the witness's public key; a tlog-policy file says how many | One small POST per head. The witness learns origin, size, root, cadence | **Chosen.** MAOS's note is already this format; several independent implementations exist (litewitness, transparency-dev witness) and a community network. |
| Sigsum's earlier witness protocol | Yes | n/a | n/a | Superseded: the Sigsum log server "implemented the new witness protocol, agreed together with other parties" (https://gitlab.sigsum.org/sigsum/core/log-go/-/blob/v0.16.0-dev.0/NEWS), and its `witness.md` was moved (https://github.com/sigsum/sigsum/blob/main/witness.md). |
| RFC 3161 time-stamp authority over the head (https://www.rfc-editor.org/rfc/rfc3161) | No: a TSA signs "this hash existed" and keeps no log state to compare | Needs CMS and X.509 parsing, not in the standard library | Public TSAs; each head's hash leaves the Host | Rejected as the anchor. A fine freshness add-on later; not read in depth. |
| OpenTimestamps (https://opentimestamps.org/) | No | Needs calendar proofs and Bitcoin headers | Hours of latency | Rejected for the same reason. |
| Publishing heads to a public log | Depends on that log's own witnessing | Needs that log's tile and checkpoint rules | Public exposure of every head | Rejected: the same witnesses would still be needed, with an extra hop. Not researched in depth. |
| An operator-run witness of our own design | Yes | Yes | Operator cost | It is the first row with the operator as the witness operator (OD-1 C), not another protocol. |

**Versions (read 2026-12-25).** signed-note, tlog-checkpoint, tlog-cosignature and tlog-witness are all tagged `v1.1.0` on one commit (`b2dd9892…`, 2026-10-07; GitHub tags API). tlog-cosignature v1.0.1 (2026-03-28) has no ML-DSA-44 text; v1.1.0 adds it, defines subtree cosignatures and the timestamp. tlog-policy and tlog-proof are untagged and were last changed on 2026-11-11 (GitHub commits API); 37.0 pins each by the digest of the page text it read. tlog-mirror is v0.1.0 and is not used.

**The exchange** (tlog-witness v1.1.0, `add-checkpoint`):

1. The worker reads the newest stored head `(size, root, note)` and the witness's pointer `old` from `tlog_witness` (0 when none).
2. It builds the request body: `old <N>`, zero to 63 proof lines, an empty line, the note exactly as stored. A note may carry several signatures; the witness verifies the one of the key it trusts for the origin and ignores the rest (spec text). The Host's Ed25519 line has the key name equal to the origin, which is the vkey a witness is configured with: `maos/tlog/v1/<id>+<id4 hex>+base64(0x01 || key)`, the same string as the E36 trust-file vkey (E36 `contract.yaml` `vkey_exact`).
3. It POSTs through the `witness` outbound class (contract `outbound`). `http_post_exchange` returns status and body.
4. 200: the body is signature lines. The Host keeps only lines that name a configured witness key, whose payload length is right and whose signature verifies over the stored note, with a timestamp no more than five minutes ahead of the Host's clock; it appends them to the stored note in one transaction and advances the pointer. 409: the body is the witness's latest size; the Host sets the pointer, builds a new proof and retries once. The other statuses are in the contract's table.
5. The worker never trusts a line it did not verify and never moves a pointer except on a verified 200 or a 409 body.

**Cosignature bytes.** A line is `U+2014 SP name SP base64(id4 || timestamp_u64be || signature)`.

* Type `0x04`, Ed25519: 76-byte payload, 104 base64 characters. The signed message is `cosignature/v1 LF`, `time <decimal> LF`, then the note text. It does not commit to the cosigner name, so one key serves one role.
* Type `0x06`, ML-DSA-44: 2,432-byte payload, 3,244 characters. The message is the `CosignedSubtree` structure: the 12 bytes `subtree/v1 LF NUL`, a one-byte length and the cosigner name, the 64-bit timestamp, a one-byte length and the origin, `start` 0, `end` the size, the root. The signature is FIPS 204 `ML-DSA.Sign` with an empty context. The empty context is read from torchwood's `mldsa.Verify(k, m, sig, nil)` (https://github.com/FiloSottile/torchwood/blob/main/cosignature.go, read 2026-12-25); the C2SP text says only "according to FIPS 204", so 37.0 captures vectors from two implementations before it freezes. ML-DSA cosignatures do not cover extension lines and torchwood refuses a note that has one; a MAOS note has none.

Both layouts are the same note-line shape the Rust strict reader and `parse_note` already accept (a payload of five bytes or more, `crates/maos-audit/src/note.rs:298-301`, `verify.py:670-672`).

## 5. Seam W2: the consistency proof a witness needs

**How the Host obtains it.** The proof is an RFC 6962 consistency proof between the witness's size `N` and the size `M` of the head being submitted. `maos_tlog::proof::consistency_proof` already builds it from any `NodeSource` (`proof.rs:103-116`), and `verify_consistency` is its inverse (`proof.rs:185-235`). A story-3 function `proof_between(conn, leaves, N, M)` wraps it over `StoreNodes` plus `ExpiredNodes` and returns `witness_size_unprovable` instead of a `Corrupt` error when a size lies where neither rows nor tiles exist. It runs on the cycle's read connection with no lock held. Its cost is bounded by the store's own design: completed 1,024-leaf blocks come from `tlog_node` and only the two ragged edges (at `N` and at `M`) read rows, at most about two blocks of rows (`store.rs:267-269`); that is an inference, not a measurement, and 37.3 records the measured time at the 56-million-row scale of E36's baseline.

**The pointer.** `tlog_witness.last_size` and `last_root` hold the witness's latest cosigned head as the Host stored it. A restart between the send and the store leaves the pointer one head behind: the next request carries a stale `old`, the witness answers 409 with its real size, and the Host retries once with a proof from that size. That size is always one the Host signed and stored, because it only submits stored heads.

**The pin.** Two things delete what a proof from `N` needs: head pruning and expiry tiles.

* `prune_checkpoints` deletes every checkpoint older than seven days that is not the last of its UTC day (`prune.rs:22-49`). The delete gains `AND size NOT IN (SELECT last_size FROM tlog_witness UNION SELECT last_sent_size FROM tlog_witness)`.
* Expiry stores tiles for the retained sizes inside a range (`expiry.rs:413-441`, `retained_inside` reads `tlog_checkpoint`), so a pinned row is a retained size and gets its tiles. Without the pin, a witness that held a size the Host had already pruned and then expired over would force `witness_size_unprovable` for good.

**What a pin cannot do.** If an outage outlasts seven days and a head was lost from the table before the pin existed (an upgrade), or the operator replaces the witness, the new witness starts at 0 and needs no proof; an old witness holding an unprovable size is an `unprovable` conflict and the operator's remedy is a new origin (E36 `new_origin_evidence`), documented in `audit status`.

**Bytes.** The new table and every appended note byte are charged to `tlog_state.store_bytes` in the same transaction (`store.rs:25-58`); the added note bytes carry no extra row overhead.

## 6. Seam W3: the witness is unreachable

**The rule** (INV-5, AD-10, AD-11): the witness is the one control whose failure mode is `unwitnessed_continue`. Whatever happens to a witness, appends are untouched, heads are signed on the cycle's own cadence, no cosignature is added, nothing is queued, and nothing is ever described as witnessed that is not.

**Why it holds by structure.** The worker is a second blocking thread. It never runs inside `run_cycle` (`checkpoint.rs:807`) or `force_checkpoint` (`:950`), never holds the rotation gate, the erasure flock or the adapter mutex across a request, and writes once per accepted response through the same write path the cycle uses (`cycle.rs:445`). A hung witness costs the worker's thread and nothing else; the request timeout (default 15 s, range 1 to 120) bounds even that.

**States per witness.** `none_configured` (no key set), `never` (configured, no exchange yet), `witnessing` (the last exchange cosigned), `unreachable` (connect, timeout, 5xx, 429, reset, DNS), `ahead` (409 with a size above the head), `conflict` (a second 422), `rejected` (403, 404, 400, a refused redirect). Backoff after a failure is 15 s doubling to one hour, reset by a success; a 429 `Retry-After` can only lengthen it.

**What marks a checkpoint "not externally witnessed".** Nothing is stored as a flag. A head is externally witnessed by `W` exactly when its stored note holds a line of `W` that verifies; every printer derives it: `maosctl audit status` (per witness: state, since when, last cosigned size and time), the export summary, and the verifier. The bundle's own index keeps E36's frozen text for every note, which is true of its claim and never read as a claim of witnessing (section 8). A flag column would be a second source of truth that a restore could desynchronise.

**Episodes.** One telemetry row `witness.unreachable` when a witness leaves `witnessing`, one `witness.recovered` when it returns, through `try_journal` (`checkpoint.rs:890`), so a full disk loses a row and not the cycle. `ahead` and `conflict` write `witness.ahead` and `witness.conflict` once. These rows are telemetry, never evidence (E36 `retention.journal_row`).

**Export.** An export forces a head (E36). A new head has no cosignature, so the export asks each witness once, in parallel, and waits up to `audit_witness_export_wait_secs` (default 20, 0 means do not wait); what arrived is attached and the rest of the bundle is not delayed. If none arrived the export proceeds as not externally witnessed and ships the latest witnessed note as `earlier.note` with `consistency.json` from it to the head (both are E36 allow-list members and the index already names `earlier.note`, `verify.py:1568`), so the verifier can print "witnessed through size W of H". This needs 36.3's export to let a story add lines and choose `earlier.note`; that is an assumption to confirm in 37.4 (section 17).

**The control row** `witness` (contract `controls`): `unwitnessed_continue`, the ruling named, the fault test "a witness that never answers for ten timeouts while appends run" and the planted red "run the call inside the cycle thread".

## 7. Seam W4: offline mode and the air gap

**Air-gapped Hosts keep working with no witness.** With `audit_witnesses` absent (the default; AD-15, absent means closed) no worker starts, no socket opens and `audit status` says `none_configured`. The air-gap build has no HTTP client at all (`crates/maos-bin/Cargo.toml:37`). Bundles verify exactly as in E36, with the E36 text.

**Offline cosigning for a Host that can never reach a witness** (AD-10: "offline mode writes a checkpoint file for later cosigning and imports a cosigned note"):

1. `maosctl audit witness export-request --witness <name> [--old N] [--out FILE]` writes the exact bytes of the `add-checkpoint` request body for the newest head and the witness's pointer. `curl --data-binary @FILE` on any networked machine posts it; the body is self-contained (old size, proof, note).
2. The operator carries the 200 answer back as a file.
3. `maosctl audit witness import --witness <name> --response FILE (--request FILE | --size N)` verifies each line against the configured witness key and the stored note, attaches the valid ones and advances the pointer. It opens no socket and exists in every build.

A 409 answer is not an error to lose: the import refuses it, prints the size and the command to regenerate the request with `--old`. The import refuses a response for another origin, size or key, a flipped bit, an empty file, and a replay of an older response when the stored size is larger (the pointer never moves back). Control row `witness_import`, `closed`, planted red "skip the signature check on import".

The carried file crosses a gap: its authenticity is the signatures inside it, not the channel; a tampered request makes the witness refuse, a tampered response makes the import refuse.

## 8. Seam W5: offline verification by verify.py

**What the auditor holds:** the bundle, the E36 trust file (v1, or v2 for ML-DSA), and now optionally a tlog-policy file. The verifier stays standard-library-only Python 3.9, reads no network, no clock, no Host file, and takes no key or policy from the bundle (E36 `verifier.never_reads`).

**New flags** (all unfrozen): `--witness-policy FILE`, `--witness-checkpoint NOTE`, `--receipt FILE`. A path inside the bundle directory is `trust_inside_bundle` as for E36's flags (`verify.py:1470-1481`).

**Policy.** The C2SP tlog-policy grammar: `log`, `witness`, `group` (`all`, `any` or `k`) and `quorum` lines (https://c2sp.org/tlog-policy, read 2026-12-25). Refusals are `input_unreadable`: any other line, a repeated name, a name used before it is defined, `k` outside `1..n`, a public key listed twice, a missing or doubled quorum. A `log` line must name a key pinned in the trust file with use `checkpoint`, so a policy copied from another project cannot change which Host key counts. Limits: 32 logs, 32 witnesses, 32 groups (the spec's recommended floor).

**Evaluation on the head.** For each note line whose name and four-byte hint match a policy witness key: check the type and payload length; check the signature over the message of section 4; take the timestamp from the line. A line that matches and fails is class `witness_signature` (signed-note: a known key that fails rejects the note). A line that matches no policy key is ignored, as E36 ignores it. Then the quorum is evaluated over the witnesses that verified. Outcome:

| Case | Text printed | Verdict |
|---|---|---|
| No `--witness-policy` | `witness: not externally witnessed` (E36's text) | unchanged; the fixture is untouched |
| Policy with `quorum none` | `not externally witnessed (the policy requires none)` | unchanged exit |
| Quorum met on the head | `externally witnessed: quorum Q met by W1, W2` with the witnesses' signing times as a claim | exit as the rest of the run |
| Quorum not met | the witnesses that signed and the ones that did not | class `witness_quorum`, exit 1 |

JSON gains `witness` (the string), `witnesses`, `witnessed_through`, `witness_policy_sha256` and `truncated_tail`, all additive and never compared by an E36 expected file (E36 `json_verdict.other_keys`). When the bundle ships `earlier.note` and `consistency.json`, the policy is evaluated on that note too, the proof is checked as E36 does, and `witnessed_through` reports the larger covered size. The verdict about the head never improves because an earlier head was witnessed: the line "witnessed through size W of H; the last H-W leaves are Host-signed only" is information.

**ML-DSA in the verifier.** Verification of `0x06` lines (witnesses and the Host) is FIPS 204 `ML-DSA.Verify` for ML-DSA-44 written from the standard with `hashlib.shake_128` and `shake_256`. It is written independently of the Rust crate (E36's independence gate forbids shared source, 8 lines or 40 syntax nodes, E36 `verifier.independence_gate`) and is checked against NIST's ACVP `ML-DSA-sigVer-FIPS204` vectors (https://github.com/usnistgov/ACVP-Server/tree/master/gen-val/json-files/ML-DSA-sigVer-FIPS204, listed 2026-12-25) and against signatures captured from torchwood. Its speed is not known: an inference of tens to a few hundred milliseconds per signature in CPython; 37.7 measures and fails above 2 s per signature on Python 3.9.

**Why E36's fixture passes unchanged.** No new class, flag or text is reachable without a new flag or a v2 trust file; the shared cases take the old code path; the E36 expected files compare five keys the new code leaves alone. Story 37.1 makes that a gate rather than a claim: the digest of `evidence-core-v1` is pinned, every case runs under the new verifier on Python 3.9 and 3.12, and the E36 verifier at its exit commit is run over E37's shared cases, including bundles whose note carries cosignature lines.

## 9. Seam W6: the truncated tail

**Definition.** A log presented as ending at size `H` when a witness the auditor trusts cosigned a size `W > H` for the same origin.

**Three places it is detected**, and one it is not:

1. **In the verifier, with a witness-served note.** The auditor fetches the witness's latest checkpoint for the origin (GET `<monitoring prefix>/<sha256 of origin, hex>/checkpoint`; the witness MUST include its cosignatures and the log's) or takes a later bundle's note, and passes it as `--witness-checkpoint`. The verifier checks the Host's signature on it under the trust file's head policy and the quorum under the policy, then compares sizes:

| Witnessed size `W` against bundle head `H` | Result |
|---|---|
| `W > H` | class `truncated_tail`. `prefix` is `consistent` if a supplied proof from `H` to `W` verifies, `undecided` if none is supplied, `inconsistent` (and class `inconsistent_head`) if one fails |
| `W = H`, same root | consistent |
| `W = H`, other root | `inconsistent_head` (a fork at one size) |
| `W < H` | needs `consistency.json` for `W` to `H` (the auditor asks for an export `--since W`, E36 36.4); absent is `evidence_required_missing`, a proof that fails is `inconsistent_head`, a proof that verifies is consistent and `witnessed_through` becomes `W` |

2. **In the Host, at its next exchange.** A 409 whose size is above the stored head's size makes the witness `ahead`: the Host was rolled back, or restored (E36 stated that a paired restore of the database and the signer file is silent: its `threat_model.paired_restore_of_database_and_signer_state`). The Host reports `degraded_witness_ahead` and one `witness.ahead` row, keeps appending and signing, and moves no pointer. This closes E36's stated limit in the case a witness cosigned above the restored point.
3. **At export.** When no `--since` is given the export attaches the latest witnessed note and its proof (section 6), so the auditor sees the witnessed size without asking.

**Resume.** `maosctl audit resume` abandons heads above a size (E36). If a witness cosigned above the resumed size, the abandoned head is exactly the fork the witness exists to catch and the origin cannot be witnessed again. `resume` refuses unless `--abandon-witnessed` names it and then says so and recommends `new-origin` (story 37.12; control row `witnessed_tail`).

**Not detected, stated.** Rows after the last cosigned head (the window is the witness interval plus any outage); a cut made before any witness saw the rows; a witness that was never asked; a quorum of witnesses that all sign a fork.

**E36 keeps its verdict.** `--consistent-with` with a larger supplied head stays `inconsistent_head` (`verify.py:2061-2064`).

## 10. Seam A1: the algorithm set

**Which algorithm is second.** ML-DSA-44, FIPS 204 (https://csrc.nist.gov/pubs/fips/204/final).

| Candidate | Post-quantum | C2SP note type | Verdict |
|---|---|---|---|
| ML-DSA-44 | yes (NIST category 2) | `0x06`, assigned by signed-note v1.1.0 (https://c2sp.org/signed-note@v1.1.0); tlog-checkpoint and tlog-witness say it SHOULD be used | **Chosen** |
| ECDSA P-256 | no | `0x02`, "as implemented by transparency-dev/witness" only | Rejected: adds nothing against the stated threat |
| ML-DSA-65, ML-DSA-87 | yes | none | Rejected: no note type; larger (an ML-DSA-65 signature is 3,309 bytes per the research report, ref. [279]) |
| SLH-DSA | yes | none | Rejected: no note type |
| Composite ML-DSA with Ed25519 (Obsigna's profile) | yes | none | Rejected for notes: two lines and a required-algorithms rule give the same assurance in the existing format |
| Ed448 | no | none | Rejected |

ML-DSA-44 sizes: public key 1,312 bytes (the C2SP text says so), signature 2,420 bytes (FIPS 204; torchwood's `MLDSA44SignatureSize`); parameters in the contract.

**Library.** Versions and dates are those crates.io showed on 2026-12-25; "in `Cargo.lock`" is read from the worktree's lock file (`grep` found none of the four).

| Crate | Version | Licence | In `Cargo.lock` | Would add | Note |
|---|---|---|---|---|---|
| [`ml-dsa`](https://crates.io/crates/ml-dsa) | 0.1.3 (2026-12-09) | Apache-2.0 OR MIT | no | `module-lattice` 0.2.7 (Apache-2.0 OR MIT), `shake` 0.1.0 (MIT OR Apache-2.0), `ctutils` bump 0.4.5 to 0.4.7 or later | README: never independently audited; MSRV 1.87 (crates.io) or 1.91+ (badge) |
| [`fips204`](https://crates.io/crates/fips204) | 0.5.2 (2026-12-20) | MIT OR Apache-2.0 | no | `rand_core` 0.6.4 beside the locked 0.9.5 and 0.10.1 (`deny.toml:55` `multiple-versions = "deny"`: a skip entry); `sha3` 0.10.9 and `zeroize` already locked | audit status not read |
| [`libcrux-ml-dsa`](https://crates.io/crates/libcrux-ml-dsa) | 0.0.13 (2026-12-09) | Apache-2.0 | no | not read | pre-0.1; maintainers' verification claims not read |
| [`aws-lc-rs`](https://crates.io/crates/aws-lc-rs) | 1.20.0 (2026-12-12) | ISC AND (Apache-2.0 OR ISC) | no | a C library build (`aws-lc-sys`) | `ring` 0.17.14 in the lock has no ML-DSA; air-gap and static shape not evaluated |

The recommendation (OD-3 A) is `ml-dsa` 0.1.3: the same family as the `signature`, `hybrid-array`, `crypto-common`, `pkcs8` and `const-oid` crates already locked, so the additions are `module-lattice` and `shake` and a bump of `ctutils` from 0.4.5 (`Cargo.lock:1064`) to 0.4.7 or later. Its README says it "has never been independently audited"; the compensation is that every vector runs through two other implementations. It is a dependency of `maos-audit` only: `maos-tlog` stays pure, and `maos-iac` verifies cosignatures through an injected trait as it already signs through one (E36 `signature_list.signer`).

**Keys.** The Host derives an ML-DSA seed from the audit seed by HKDF-SHA-256 with info `maos.evidence.mldsa44.v1` (heads) and `maos.manifest.mldsa44.v1` (manifests and audit bundles), mirroring E36's split between the evidence key and the manifest key; a key never signs the other's purpose (E36 `evidence_subkey.cross_use`). No new secret is stored. Contexts differ per use: empty for C2SP notes and cosignatures (the spec), `maos.audit-signature.v2` for manifests, so a note signature is not a manifest signature.

**The signature object** (`crates/maos-audit/src/signature.rs`): `Algorithm::MlDsa44` with the name `ML-DSA-44`; `key_id` over the raw public key of the algorithm (the rule `SHA-256('maos.key-id.v1' 0x0A algorithm 0x0A key)[:16]` is unchanged, the 32-byte restriction goes); an entry's signature is 128 hex characters for Ed25519 and 4,840 for ML-DSA-44; the policy gains `required_algorithms`. `Signer` and `KeySignature` become algorithm-tagged byte vectors with the Ed25519 paths byte-identical.

**Trust file v2** (`maos.verifier-trust.v2`): the five v1 keys plus `required_algorithms`; `accept_algorithms` may name `ML-DSA-44`; keys of type `0x06` are accepted; v1 files load unchanged; an E36 verifier refuses a v2 file as `input_unreadable`, which is the intended fail-closed answer.

**Audit schema v2** (AD-6, SQ-3, OD-4): `maos.audit-segment.v2` and `maos.audit-bundle.v2` carry a `signatures` list and no `signature_block`; the projection and digest rules are E36's with the schema string changed; they are written only when ML-DSA signing is on. An E36 verifier reads a v2 manifest as no v1 manifest (the range is `expiry_unrecorded`) and the E36 Rust command refuses a foreign algorithm: both fail closed. The bundle schema file is `schemas/audit-bundle.schema.json` (const `maos.audit-bundle.v1`, `signature_block` required) and the writer is `crates/maos-audit/src/sealed_export.rs:257`.

**Export control.** `REQUIRED_CRYPTO_PRIMITIVES` and the ECCN document name ML-DSA-44 and the crate in the story that adds the dependency (`xtask/src/check_export_control.rs:39-46`); no ECCN determination is claimed by the gate.

## 11. Seam A2: downgrade refusal

| Attack | Control | Outcome |
|---|---|---|
| Strip the ML-DSA line from a head and re-issue the index | Trust v2 `required_algorithms` | `policy_downgrade` (new class), exit 1; E36's order of classes is kept, the check applies only when E36's head policy would have passed |
| Present only a weaker algorithm | `accept_algorithms` excludes it | `policy_algorithm` (E36 class) |
| Lower the threshold or the algorithm list inside the bundle | Keys and policy come from the auditor only | not possible (E36 `never_reads`) |
| Confuse algorithms between lines | The id4 hint includes the type byte; the pinned key's algorithm selects the payload grammar and the message; an entry's algorithm string must equal the pinned key's (E36 v1.5.1) | the entry is invalid |
| An old verifier ignores the new line | Intended: E36 verifiers ignore unknown lines. An auditor who needs the post-quantum guarantee uses a verifier and trust file that require it | disclosed in the claim row and the verifier README |
| The Host publishes a head without a required algorithm | The signer publishes a head only when every `audit_required_algorithms` algorithm signed it; otherwise `checkpoint_algorithm_required`, no head advances, one `checkpoint.failed` row, appends continue (the E36 no-key path) | refused |
| Forge one of a witness's two signatures | The witness policy groups the witness's Ed25519 and ML-DSA keys with `all` | the group fails |
| Configure a requirement the Host cannot meet | Boot refuses (`host_config_setting`), and `preflight --upgrade` names it first (as E36 `audit_keep_days` below the floor) | refused at boot |

Control row `signature_algorithm_policy`, `closed`, planted red "count a missing required algorithm as satisfied".

## 12. Seam R1: receipt export

**Reading.** "Receipt export in a format other tools read" (PRD E37) is read as: one logged action, as a self-contained proof a person can hand to someone else. The PRD does not define the word; the research report asks for signed hash-linked action records (refs. [178], [314]) and E36's own "receipts" (scrub, expiry, backfill, resume) are internal signed messages, not exports. OD-5 asks the operator.

**Format** (OD-5 A): `c2sp.org/tlog-proof@v1` (https://c2sp.org/tlog-proof): a first line naming the format, an optional `extra` line, `index <leaf index>`, the base64 inclusion proof, an empty line and the checkpoint note verbatim including every cosignature. Files end in `.tlog-proof`.

**What goes in `extra`.** One canonical JSON object `maos.receipt-record.v1` with the leaf index, the leaf hash and the row record exactly as E36's `rows.jsonl` writes it (the salt or the pc form, so payload privacy is that of a bundle). The format says `extra` is not authenticated; `verify.py --receipt` therefore recomputes the leaf hash from the record by E36's leaf rules and checks it, then checks the inclusion proof (`verify_inclusion`, `verify.py:341`) against the root of the checkpoint, the Host signature under the trust file and the quorum under the policy. A generic tool, which cannot apply MAOS's leaf rules, verifies the signatures and that the leaf hash in `extra` is in the tree; binding that hash to the record needs the documented MAOS rules. That limit is stated.

**Which checkpoint.** The newest stored head larger than the leaf index that carries a verified witness line, else the newest head, and the export says which.

**Proof source.** `inclusion_proof` over the same node source as section 5 (`proof.rs:63-99`).

**Third-party reader.** A pinned torchwood harness in CI (OD-6) verifies one receipt and one cosigned checkpoint under a policy. This is "another tool reads it". It does not make E37 Excellent for OKR-2 ("verified by a tool this project did not write" over a real-case evidence bundle): the rows still need MAOS's leaf rules. E37 does not claim Excellent.

**What a receipt is not.** A per-row signature (AD-10), a MAOS-only format, or a statement that the action was authorised (E36 `receipts.receipt_semantics`).

## 13. Cost: write latency and disk growth

**Latency.** Nothing is added to the append path: the log row is written before delivery as today (I2) and the worker runs on its own thread. What the witness can still cost is writer contention: one small `IMMEDIATE` transaction per accepted response under the adapter's fair mutex, and a proof read through the rotation gate for a moment. Both happen at most once per witness per interval. The acceptance is E36's own rule, unchanged (E36 baseline record `docs/testing/e36-audit-baseline.md:231-296`): five counterbalanced pairs per load; allowed regression max(10%, the baseline's spread) per measure (append P50, append P99, committed appends per second); the median of the five paired regressions at most 10%; a run that beats the baseline beyond the allowed bound is no pass. Loads: `steady` (cycle every 10 s, witness interval 10 s, the worst case) and `backfill` (the production 200 ms gap). Witness conditions: answering in about 1 ms, answering after 2 s, never answering (client timeout 15 s), refusing connections. The baseline arm is E36's: the same harness with no evidence store; the witness-off cycle is also run and reported so the witness's own increment is visible. The run is hours long and belongs to the named machine of E36 OD-10, run by the operator or Main, never by the building agent and never in CI (story 37.13 builds the harness mode and the loopback witness and stops there).

**Disk.** Arithmetic, for the default settings and an origin of 45 characters:

| Piece | Bytes |
|---|---|
| E36 note: three text lines, the blank line and one Ed25519 line (46 + 10 + 45 + 1 + 143) | about 245 |
| One Host ML-DSA-44 line (4 + 45 + 1 + 3,244 + 1) | 3,295 |
| One Ed25519 witness line, name of 48 characters (4 + 48 + 1 + 104 + 1) | 158 |
| One ML-DSA-44 witness line (4 + 48 + 1 + 3,244 + 1) | 3,298 |
| Row cost of a `tlog_checkpoint` row besides the note (`schema.rs:38` plus 8 overhead) | 56 |

At the default checkpoint interval (60 s) a head is signed at most 1,440 times a day, and witness lines are added on at most 288 of them (interval 300 s). With the Host's ML-DSA line on and one Ed25519 and one ML-DSA witness: 1,440 x (245 + 3,295) + 288 x (158 + 3,298) = 5.10 MB + 1.00 MB, about **6.1 MB a day**, and since checkpoints are kept in full for seven days (`prune.rs:18`) **about 43 MB** at rest in the table, then about 7 KB a day. With E36's configuration (Ed25519 only, no witness) it is 1,440 x 245 = 0.35 MB a day and 2.5 MB. With a witness on Ed25519 only and the Host on Ed25519: 0.40 MB a day. At the minimum interval of 10 s with everything on, the bound is 8,640 x 3,540 + 8,640 x 3,456 (witness interval 10 s) = 60 MB a day and 420 MB held, which is why the witness interval is a separate key and why 37.13 reports the figure for the configuration it runs. Heads are signed only when new leaves exist (`publish_head` returns early otherwise, `cycle.rs:424-431`), so an idle Host adds nothing.

Against rows: E36 measured 612.5 bytes a row after rotation with the spike (`docs/testing/e36-audit-baseline.md:191`) and about 127 committed appends a second under load; a day at that rate is about 11 million rows, 6.7 GB, so 6.1 MB is 0.09%. At low append rates the heads dominate: one row a minute is 0.9 MB a day of rows against up to 6.1 MB of heads. The acceptance therefore has two lines: bytes per row after a forced rotation in the same harness at most +2% against the witness-off cycle (a proposed threshold, the operator may change it), and the closed-form bound above holds for every configured witness. A planted red grows the note by a line per head and fails the second.

**Also recorded:** resident memory of the process during a backfill with a hung witness; threads added (one).

## 14. Threats covered and not covered

Adversaries are E36's A1 (writes the SQLite files, holds no key), A2 (the Host or its operator: holds the audit seed and the signer state), A3a (alters a bundle after export), A3b (supplies the trust file, the verifier or the whole bundle), plus W (a malicious or wrong witness), N (a network attacker) and Q (a forger who can break Ed25519 and not ML-DSA-44).

| Threat | Covered? | By what |
|---|---|---|
| A2 cuts the tail and re-signs a smaller head | **Yes**, for rows below the last cosigned head, when the auditor obtains a witness-served or later cosigned note | `truncated_tail` (section 9), Host-side `ahead` |
| A2 forks the history at one size or rewrites below a witnessed head | **Yes** against an honest witness in the auditor's quorum | `inconsistent_head`; the witness refuses a second branch (409 or 422), so the second branch is unwitnessed and fails a quorum |
| A2 restores the database and signer state together | **Yes**, only when a witness cosigned a larger head | state `ahead` at the next exchange; not otherwise |
| Rows after the last cosigned head | **No** | stated: the window is the witness interval plus any outage; export waits briefly for a fresh cosignature |
| Cut before any witness saw the rows | **No** | stated |
| A quorum of witnesses that signs a fork, or one witness that signs two forks | **No** | needs monitors and witness gossip, not built |
| Witness unreachable, slow, hostile or hung | **Covered as availability**: appends and heads continue, the head is marked unwitnessed | structure of section 6 |
| N modifies or replays a request or an answer | **Yes** | HTTPS through the outbound factory; a cosignature binds origin, size, root and the witness's time; import refuses replays |
| Algorithm downgrade (A3a) | **Yes** when the auditor requires the algorithm | section 11 |
| Q forges Ed25519 | **Partly**: heads and cosignatures are protected when ML-DSA-44 is required; receipts and the bundle index are not | stated claim boundary (OD-2) |
| What a witness learns | **Disclosed**: the origin (it holds the log id), the size, the root, the cadence; never row content, principals or payloads (INV-11) | operator configures which witness; default is none |
| Freshness | **No** | a cosignature time is the witness's claim; the verifier reads no clock (E36 unchanged) |
| An old E36 verifier | **Passes** a Host-signed head with cosignature lines | intended; E37's verifier and policy are what require witnessing |
| Compromised or retired witness key | **Operator action** | edit the auditor's policy; the verifier takes no key from a bundle |
| Library bug in the ML-DSA crate | **Partly**: two other implementations check the same vectors | OD-3 |
| A3b supplies the verifier or the policy | **Nothing holds** | as E36 |

## 15. Controls and failure modes

Each control adds its row to `docs/controls/failure-modes.toml` in its own story, with a fault test and a planted red (`contract.yaml` `controls`):

| Id | Mode | Story | Planted red |
|---|---|---|---|
| `witness` | `unwitnessed_continue` (the one recorded exception) | 37.4 | run the request inside the cycle thread |
| `witness_import` | `closed` | 37.5 | skip the signature check on import |
| `signature_algorithm_policy` | `closed` | 37.9 | count a missing required algorithm as satisfied |
| `witnessed_tail` | `closed` | 37.12 | let `resume` abandon a witnessed head silently |

Planted reds for the verifier and the golden set live in their stories: a cosignature over another size, a flipped bit, a witness-served note larger than the head, a stripped ML-DSA line under a requirement, a receipt with the wrong leaf hash, and a one-byte edit of the E36 fixture.

## 16. Stories and lanes

**Requirements.** The epic file carries none, so they are written here (EARS), one owner each, and the stories cite them as `covers`.

- **E37-REQ-01 (37.0; INV-8, AD-12):** Before any E37 code exists, the golden set `evidence-anchor-v1`, its expected verdicts, the Host scenario table and the pin of E36's fixture shall be committed together and frozen, and a changed digest without a new version shall fail the check.
- **E37-REQ-02 (37.1; AD-10, INV-10):** When the E37 verifier runs E36's fixture every case shall return its E36 verdict, and when E36's verifier at its exit commit reads an E37 bundle whose note carries cosignature lines it shall return the verdict it returns without them.
- **E37-REQ-03 (37.2):** When the Host builds or reads a witness exchange, the request body, the cosignature messages and the note lines shall equal the frozen vectors byte for byte for both signature types.
- **E37-REQ-04 (37.3; AD-10):** When a witness holds an earlier size, the Host shall build the consistency proof from it across rotation and expiry, shall never prune or expire away a size a witness holds, and shall charge every added byte to the rotation counter.
- **E37-REQ-05 (37.4; INV-5, AD-11):** When a witness is configured, the Host shall obtain cosignatures off the append path, and when none can be obtained it shall keep appending and signing, mark the head not externally witnessed and never claim witnessing.
- **E37-REQ-06 (37.5; INV-4, AD-10):** When a Host cannot reach a witness it shall write the exchange to a file and accept a carried answer only if it verifies against the configured key and the stored head, and a Host with no witness shall behave exactly as in E36.
- **E37-REQ-07 (37.6; INV-4, OKR-2):** When an auditor supplies a witness policy the verifier shall verify cosignatures offline and report the witness status, and when it is given a witnessed note larger than the bundle head it shall detect the truncated tail.
- **E37-REQ-08 (37.7; AD-2):** When a head or a cosignature is ML-DSA-44 the standalone verifier shall verify it from the standard library alone, and when the trust file requires an algorithm that no counted signature carries it shall refuse.
- **E37-REQ-09 (37.8; AD-2):** The signature object shall name ML-DSA-44 beside Ed25519, derive, sign and verify with it under a policy of accepted and required algorithms, and every vector shall agree with two other implementations.
- **E37-REQ-10 (37.9; AD-2, AD-6):** When ML-DSA signing is configured the Host shall sign heads with it, write the v2 trust file and audit schemas and refuse to publish a head that lacks a required algorithm; when it is not configured it shall write E36's v1 bytes unchanged.
- **E37-REQ-11 (37.10; OKR-2):** The Host shall exchange cosignatures with an independent witness implementation, and one exchange with a witness on a public list shall be frozen as a transcript.
- **E37-REQ-12 (37.11; INV-4):** The Host shall export one logged action as a tlog-proof that the standalone verifier checks and an independent tool reads.
- **E37-REQ-13 (37.12; INV-5):** When a witness holds a larger head, or a resume would abandon a witnessed head, the Host shall say so and shall refuse the resume.
- **E37-REQ-14 (37.13; OKR-2):** With witnessing on, append latency and disk growth shall stay inside E36's rule.
- **E37-REQ-15 (37.14), E37-REQ-16 (37.15), E37-REQ-17 (37.16):** The witnesses of invariants I1, I2 and I4 shall be strengthened as each invariant file names, by a property test and corpus the invariant gate accepts, or the remaining gap shall stay named.
- **E37-REQ-18 (37.17; OKR-2):** The release journey shall verify, on one tree, a cosigned bundle, an unwitnessed bundle, a detected truncated tail and a receipt, with E36's journey and fixture still green.

Table order is build order. Full text, acceptance and planted reds are in [tickets.toml](../tickets/tickets.toml).

| Story | What | After | Waits on |
|---|---|---|---|
| 37.0 | Golden set `evidence-anchor-v1` and the E36 pin frozen before any code | 36.1, 35.1 | OD-1, OD-2, OD-5, OD-8 |
| 37.1 | E36's fixture passes unchanged: the gate | 37.0 | |
| 37.2 | Witness wire codecs and cosignature messages (pure, offline) | 37.1 | |
| 37.3 | The consistency proof a witness needs, the witness table and the retention pin | 37.2, 36.2D | |
| 37.4 | The Host witness worker: unreachable never blocks, marked not witnessed | 37.3, 35.2, 36.2D | |
| 37.5 | Offline mode and the air gap | 37.3 | |
| 37.6 | The verifier reads cosignatures and finds a truncated tail | 37.1, 37.2 | |
| 37.7 | ML-DSA-44 in the standalone verifier, trust v2, downgrade refusal | 37.6 | OD-2 |
| 37.8 | The second algorithm in the signature object | 37.1 | OD-2, OD-3 |
| 37.9 | Heads signed with ML-DSA-44, trust-file v2 writer, audit schema v2 | 37.8, 37.7, 37.3, 36.2D | OD-2, OD-3, OD-4 |
| 37.10 | An independent witness is run against in CI, and one public one | 37.4, 37.6 | OD-1, OD-6 |
| 37.11 | Receipt export read by another tool | 37.6, 36.3, 37.4 | OD-5, OD-6 |
| 37.12 | Rollback and resume against a witness | 37.4 | |
| 37.13 | Write latency and disk growth with witnessing on, inside E36's baseline | 37.4, 37.9 | |
| 37.14 | I1: a refused mediation spawns no Worker | 35.1 | OD-7 |
| 37.15 | I2: receiver handoff and ACK/NACK are observed | 35.1 | |
| 37.16 | I4: durable state after errors, grants joined to their decision rows | 35.1 | |
| 37.17 | The release journey: verification only | 37.5, 37.6, 37.7, 37.9 to 37.16 | |

**Order rules.** 37.0 commits before 37.1 and 37.1 before any code story. 37.1's gate is part of every later story's verify line. The verifier stories (37.6, 37.7) and the Host stories (37.3, 37.4) share no file and can run beside each other; `verify.py`, `checkpoint.rs`, `evidence_cycle.rs`, `host_config.rs` and `signature.rs` are shared files and take dispatch only (E36 `shared_file_rule`). 37.8 and 37.9 need the dependency ruling and may move to the next minor (OD-4) without touching the witness lane. 37.14 to 37.16 are independent of the anchor.

**Epic dependencies** (top-level ticket file): E35's 35.2, the policed HTTP factory (the witness is a new outbound path), and E36's checkpoint encoding and fixture. This design also needs E36's 36.1 (the verifier), 36.2D (the cycle), 36.3 (export) and 36.4 (`--since`); the stories name them. The `undeclared-after` rule of the ticket-tree check needs epic 37 to declare epic 36 (it does) for those references.

**Kernel.** Forecast 0 tokei for every story but 37.14, which may reach kernel code and states its own delta and offsets it in the same story (spine AD-1). The five feature shapes compile at every story's exit.

## 17. Not verified and unconfirmed

Facts that could not be confirmed, each with where it is checked (the contract carries the same list):

* The differences between tlog-witness v1.0.0 and v1.1.0 beyond the ML-DSA-44 SHOULD and `sign-subtree`; whether witnesses at v0.1.0, as the TrustFabric page says of its own, accept this request body unchanged (37.0, 37.10).
* That the ML-DSA context string is empty everywhere (read from torchwood, not from the C2SP text) (37.0).
* `ml-dsa` 0.1.3's MSRV (1.87 on crates.io, 1.91+ on its README badge) against the workspace's 1.88; the effect of the `ctutils` bump on other crates; that `cargo deny`, the dependency-closure check and the air-gap shape accept the new crates (37.8). No build was run.
* ML-DSA-44 verification time in standard-library Python (37.7 measures; the estimate is an inference).
* That litewitness and the transparency-dev witness run in the CI image offline and which Go version they need (37.10).
* Whether any public witness will accept a MAOS origin and at what rate (OD-1; a person must ask).
* The name of the E36 exit commit or tag that 37.0 pins (36.5 records it).
* What the PRD means by "receipt" there (OD-5).
* That 36.3's export lets 37.4 attach lines to `checkpoint.note` and choose `earlier.note` without changing its frozen index rules, and that 36.4's `--since` still builds proofs over `StoreNodes` only.
* The audit status of `fips204`, `libcrux-ml-dsa` and `aws-lc-rs`, not read.
* Whether the tlog-witness 63-line proof limit can be exceeded: a consistency proof has at most about `ceil(log2 n) + 1` nodes (an inference from RFC 6962's recursion), so it cannot for `n` below 2^62; the client refuses to send more than 63 regardless.
* RFC 3161 and OpenTimestamps properties in section 4 are stated from general knowledge; both pages were opened, neither read in depth.
* The per-head proof build time at 56 million rows and the real witness cadence a public witness tolerates; both are measured, not assumed, by 37.3 and 37.10.
* No benchmark, test or witness exchange was run for this design.
