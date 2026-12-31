---
epic: epic-37-anchor-algorithms-and-evidence-tail
date: 2026-12-31
verdict: rejected
criteria: declared
headless: false
---

# Epic 37 retrospective: anchor, algorithms and evidence tail

The machine verdict is `rejected`: story 37.9 is not finished. See [Acceptance verdict](#acceptance-verdict).

## Epic summary

- Tickets: 37.0 to 37.8 and 37.10 `done`; 37.9 `in-review`; 37.11 `dropped` (backlog). `pending_tickets`: **37.9**. The operator chose on 2026-12-31 to run the retrospective with 37.9 open.
- Merged in PR #86 (merge `217b2a4b`): 20 commits, range `217b2a4b^1..217b2a4b`. Plans record no `baseline_revision`, so there is no per-story range; commit subjects name the story.
- Reviewed revision: `main` at `f05dda9a`.
- `tickets.py trace`: no uncovered requirement id, no dangling cover. The epic file declares no `INV` ids, so the tool lists every story's `invariants` as dangling; the ids belong to the initiative.
- Ticket records: the plan front matter was added by `45755411` (on `main` since PR #89). It was crossed between 37.6 and 37.7; this run corrected both files.
- Evidence read: the epic file, design and contract, ten build records, story files, the merged diff, CI runs, the `pch/37.9-paired-run` runbook.
- Missing evidence: session logs were not read. No build record and no commit message of 37.0 to 37.10 mentions an independent code review. The design had one (FableAnchor).
- Review lenses: adversarial, edge-case, verification-gap and a spec reconciliation, each in a fresh context over the code diff (fixtures excluded). Main then opened the code for each finding below. Where "reproduced" is written, a throwaway test or command showed it on `f05dda9a`; those files were not committed.

## Findings

### Witness state and exchange, across stories

| # | Finding | Source | Evidence | Disposition |
|---|---|---|---|---|
| F1 | An export refresh can report `cosigned` for a head that was never posted. The worker labels the answer with the head advertised **after** the attempt, not the head it sent. | [witness.rs:303-312 and 214-223](../../../../crates/maos-iac/src/adapter/transparency_log/witness.rs) | by reading | fix now, A2 |
| F2 | All witnesses share one DNS resolver thread with the rest of the process. A lookup that hangs blocks every other lookup until the OS returns. The contract's `witness_isolation` control says one witness cannot delay another. The planted test injects a resolver per transport. | [witness_host.rs:189-200](../../../../crates/maos-bin/src/witness_host.rs), [bounded_resolver.rs:194-199](../../../../crates/maos-bin/src/bounded_resolver.rs) | by reading | fix now, A3 |
| F3 | `record_cosigned` moves the pointer backwards without complaint. After size 8 then size 5, `witnessed_above(5)` is `None`, so pruning and `resume` no longer protect size 8. Both writers check staleness outside the write transaction. | [witness_state.rs:227-244](../../../../crates/maos-tlog/src/witness_state.rs) | reproduced by direct call; the race through the two writers was not run | fix now, A1 |
| F4 | Importing an older line for a key that already has a newer one reports `lines_added: 1`, adds nothing and moves `cosigned_unix` from 1799999700 to 1799999400. | [offline.rs:217-240](../../../../crates/maos-tlog/src/offline.rs) | reproduced | fix now, A1 |
| F5 | A response with the same line twice stores two identical witness lines. The online path keeps one line per key; the offline path does not. | [offline.rs:205-213](../../../../crates/maos-tlog/src/offline.rs), [exchange.rs:430-443](../../../../crates/maos-tlog/src/exchange.rs) | reproduced | fix now, A1 |
| F6 | A refused import can still create or re-key a witness row: the transaction returns `Ok` when `attach` returns false. | [offline.rs:224-243](../../../../crates/maos-tlog/src/offline.rs) | by reading | fix now, A1 |
| F7 | `resume` checks `witnessed_above` before it signs and before it opens its write transaction. An import between the two is abandoned without `--abandon-witnessed`. | [resume.rs:195-203 and 256](../../../../crates/maos-tlog/src/resume.rs) | by reading | fix now, A1 |
| F8 | "Externally witnessed" is decided by the signer name on a note line. `resume` verifies only the Host signature and stores the operator's note as given, so an unverified line can carry the label. | [witness.rs:43-50](../../../../crates/maos-iac/src/adapter/transparency_log/witness.rs), [resume.rs:296-303](../../../../crates/maos-tlog/src/resume.rs), [evidence.rs](../../../../crates/maos-cli/src/evidence.rs) | by reading | fix now, A2 |
| F9 | The offline CLI accepts a witness named like the log origin: import succeeds and status says `externally witnessed`. A witness keyed with the Host's own key passes configuration too (a signed import for it was not run). `maos serve` refuses both. | [witness_cli.rs:44-55](../../../../crates/maos-cli/src/witness_cli.rs) | reproduced for the origin name | fix now, A2 |
| F10 | A witness removed from the configuration stays in `audit witness status` and in the export summary. | [witness_cli.rs:138-154](../../../../crates/maos-cli/src/witness_cli.rs), `witness_status` | by reading | fix now, A2 |
| F11 | `import --request` drops the request's root and matches by size only. | [offline.rs:172-182](../../../../crates/maos-tlog/src/offline.rs) | by reading | fix now, A1 |
| F12 | `import` reads the whole response file before the 65,536-byte cap applies. | [witness_cli.rs:114-117](../../../../crates/maos-cli/src/witness_cli.rs) | by reading | fix now, A3 |
| F13 | One attempt sends three POSTs when the witness answers 422 then 409; the documented maximum is two. | [exchange.rs:347-368](../../../../crates/maos-tlog/src/exchange.rs) | reproduced | fix now, A3 |
| F14 | A 409 claim above `i64::MAX` makes the attempt fail with a store error. `sent_size` stays set, no outcome and no backoff are recorded. A hostile witness can do this at will. | [exchange.rs:349-352](../../../../crates/maos-tlog/src/exchange.rs) | reproduced | fix now, A3 |
| F15 | An export ask ignores backoff and `Retry-After`; only interval asks honour them. | [exchange.rs:269-276](../../../../crates/maos-tlog/src/exchange.rs) | by reading | operator, A3 |
| F16 | An inclusion proof is returned without the final eligibility check under the erasure lock that the bundle export makes. The window is small. | [inclusion.rs:186-222](../../../../crates/maos-iac/src/adapter/transparency_log/export/inclusion.rs), [export.rs:1485-1491](../../../../crates/maos-iac/src/adapter/transparency_log/export.rs) | by reading | fix now, A4 |

### Verifiers and algorithms

| # | Finding | Source | Evidence | Disposition |
|---|---|---|---|---|
| F17 | Under a trust file that requires ML-DSA-44, `verify.py` accepts an Ed25519-only note given by `--consistent-with` or `--witness-checkpoint` (exit 0). `_signed_note` discards the counted keys. | [verify.py](../../../../tools/verify-evidence/verify.py) `_signed_note` | reproduced | fix now, A5 |
| F18 | The v1 manifest path of `verify.py` does not apply `required_algorithms`; the v2 path and Rust do. | [verify.py](../../../../tools/verify-evidence/verify.py) `manifest_signature_ok` | by reading; the run did not isolate it | fix now, A5 |
| F19 | `maosctl audit verify-bundle` rejects a `maos.audit-segment.v2` manifest with exit 2, `missing field 'entries'`. The library parses it. The dispatch knows only the v1 schema id. | [subcommands.rs](../../../../crates/maos-cli/src/subcommands.rs) near line 4430 | reproduced | fix now, A5 |
| F20 | Reading `maos.audit-bundle.v2` is in the contract under OD-4a and is not built. No story claims it; no source file names the schema. | design `contract.yaml`, `audit_schema_v2.audit_bundle` | checked by search | operator, A6 |
| F21 | The shipped verifier README still says witnessing is not part of this version. | [README.md:103-111](../../../../tools/verify-evidence/README.md) | read | fix now, A5 |

### Measurement and proof

| # | Finding | Source | Evidence | Disposition |
|---|---|---|---|---|
| F22 | The harness reports checkpoint bytes as SQLite text characters. Each signature line begins with a multi-byte dash, so the figure is low. | [main.rs:1159-1165](../../../../crates/maos-bench/src/bin/audit_append_harness/main.rs) | by reading | fix in the report, A7 |
| F23 | The harness subtracts every `witness.%` row in the database from a windowed row delta. A journal row outside the window fails a correct run. | [main.rs:1193-1209](../../../../crates/maos-bench/src/bin/audit_append_harness/main.rs) | by reading | defer |
| F24 | A measured run passes with zero witness POSTs. The recorded sessions report their posts; nothing gates on them. | [main.rs:1169-1210](../../../../crates/maos-bench/src/bin/audit_append_harness/main.rs) | by reading | check in the report, A7 |
| F25 | The contract says the latency rule is E36's, unchanged, at 10%. The runbook on the paired-run branch applies E36's amended backfill floors (30% P99, 15% throughput), ruled for the one-time backfill. No ruling for Epic 37 was found. Measured backfill P99: +17.7% with a witness, +20.5% without. | `contract.yaml` `measurement.latency_rule`; `docs/testing/e37-witness-paired-run.md` on `pch/37.9-paired-run` | read | operator, A7 |
| F26 | The fixture runner compares the witness verdict only when `counts` is not null, and no clean-room leg shows that the E36 verifier refuses a v2 trust file. | [run_anchor.py](../../../../tools/verify-evidence/tests/run_anchor.py) `judge`, `eligible` | read | defer, A8 |
| F27 | The journey asserts the refresh reason only for the rollback case, not for an outage, and does not check that the inclusion proof is for the requested row. | [evidence_anchor_37.rs](../../../../crates/maos-journey-test/tests/evidence_anchor_37.rs) | by reading | fix now, A8 |
| F28 | `release.yml` does not run `evidence_anchor_37`. The release gate needs a green `discipline` run of the tagged commit, which does. | `.github/workflows/release.yml`, `discipline.yml` | checked by search | accept |

### Records and requirements

| # | Finding | Source | Disposition |
|---|---|---|---|
| F29 | E37-REQ-04g says `store_bytes` equals `counted_used_bytes`. The design and the test do the opposite on purpose: note bytes are evidence and are excluded from the log size. | [story 37.3](tickets/story-the-host-holds-one-state-per-witness-never-loses-the-size-a.md), [witness.rs test](../../../../crates/maos-tlog/src/tests/witness.rs) | reconcile, A9 |
| F30 | Stories 37.0 to 37.5 were built while `refined: false`; the epic note asks for operator approval first. | [epic file, Notes](epic-37-anchor-algorithms-and-evidence-tail.md) | operator |

### Aggregate views

- **Duplication, fix.** Line selection is written twice (online in `exchange.rs`, offline in `offline.rs`); F4 and F5 come from the difference. Keep the Python verifier separate: its independence is a requirement.
- **Size, defer.** `verify.py` grew from 2,502 to 3,127 lines.
- **Dependencies, accept.** The reconciliation reviewer reports new edges `maos-bin → maos-tlog` and optional `maos-bench → maos-tlog`, and no new cycle (by reading; not re-derived).

### Stories 37.0 to 37.5 against their own Requirements and Verification

Counts from the reconciliation reviewer. Main re-checked the causes of the `not met` rows, not every item. `M` met, `D` met with a deviation, `N` not met as written, `U` not verifiable from the repository.

| Story | M | D | N | U | Why `N` |
|---|---:|---:|---:|---:|---|
| 37.0 fixture | 10 | 10 | 0 | 0 | |
| 37.1 wire codecs | 13 | 1 | 0 | 0 | |
| 37.2 Rust algorithms | 13 | 2 | 0 | 1 | |
| 37.3 witness state | 8 | 6 | 3 | 0 | F29, F7 |
| 37.4 online worker | 9 | 11 | 2 | 0 | F1; P99 with a silent witness not measured |
| 37.5 offline exchange | 4 | 3 | 7 | 0 | F3 to F6, F9 to F11; no socket test; no combined run of both commands against the reference witness |

## Behaviour verification

On `f05dda9a`, 2026-12-31:

- `evidence_anchor_37`: passed (6.87 s). A real `maos serve` against litewitness (torchwood v0.11.0, Go 1.27.5): witnessed, witness gone, witness back, truncated tail, inclusion proof, restored cut-back.
- `run_anchor.py`: 65 of 65 verifier cases with `--all`, 3 of 3 on the default leg. No container was used.
- `maos-tlog` tests, `ml_dsa_37_2`, `witness_host_37_4`, `witness_offline_37_5`, `inclusion_proof_37_8`: 157 passed, 0 failed.
- CI: `main`'s `discipline` runs for PR #89, #93 and #101 passed. The run for PR #86's own merge failed (`workspace-test-suite`, `check-test-budget` and the gates after them); PR #88 records the causes and fixes.
- Not exercised: a public witness, a hung DNS name against the real resolver, the paired run.

## Previous-retro follow-through

Epic 43's retrospective.

| Item | Landed | Source |
|---|---|---|
| A1, skip own rows in the legacy import (dev) | yes | `9d121781`, PR #95 |
| A2, refuse a store older than its log (dev) | yes, after this run first recorded it open | PR #99, `27e5681d` |
| A3, replay rule and release fixes (dev) | yes, after this run first recorded it open | PR #99, `27e5681d` |
| A4, backup sidecar and path checks (dev) | no evidence found | none |
| A5, make the crash suite measure its names (dev, operator) | no evidence found | none |
| A6, one complete release rehearsal (operator) | no evidence found: the last dispatched rehearsals are 2026-12-28 and failed | runs 52375142433, 52369273913 |
| A7, split `directed_task.rs` (dev) | no evidence found | none |
| P1, a story that owns lifetimes across stories (operator, story author) | not applied to Epic 37: its stories were already written | none |
| P2, check what measures each headline number (main agent) | not checked | none |

## Action items

Proposed, not applied.

| # | Action | Findings | Owner |
|---|---|---|---|
| A1 | One verified-attach path for both writers: compare the pointer inside the transaction, keep one newest line per key, report what was stored, roll back a failed attach, match the request root, recheck the resume guard inside its transaction. Test with two writers | F3 to F7, F11 | dev |
| A2 | Make every "witnessed" statement true: record the submitted head, verify a line before counting it, refuse self-witnessing offline, drop removed witnesses from current status | F1, F8 to F10 | dev |
| A3 | One resolver per witness, one retry budget, a lossless claim size, a bounded response read; decide whether export may override backoff | F2, F12 to F15 | dev, operator (F15) |
| A4 | Make the inclusion proof pass the same eligibility check as a bundle | F16 | dev |
| A5 | Apply required algorithms to every note and manifest in `verify.py`, dispatch v2 segment manifests in `maosctl`, correct the verifier README | F17 to F19, F21 | dev |
| A6 | Build the `maos.audit-bundle.v2` reader or withdraw it from OD-4a | F20 | operator |
| A7 | Before the paired-run verdict: rule the backfill bound, correct the byte figure, require posts in every measured run | F22, F24, F25 | operator |
| A8 | Assert the outage reason and the proven row in the journey; compare the witness verdict in every fixture case | F26, F27 | dev |
| A9 | Correct E37-REQ-04g; amend "receipts" to "inclusion proof" in the PRD and Done when, as the epic note records | F29 | Sofia (`bmad-agent-po`) |
| P1 | Where two writers share state (a worker and an offline command), give one story the invariant and a two-writer test | F3 to F7 | story author |
| P2 | Record an independent code review per story, as Epics 35 and 36 did | evidence gap | orchestrator |

## Decision records

None proposed. The build records hold no Design Notes, Implementation Notes or frozen blocks.

## Acceptance verdict

Declared criteria: the epic's `Done when`.

| Criterion | State |
|---|---|
| OKR-2 Good: a witness cosignature verifies offline and a truncated tail is detected | shown by the journey and the fixtures; the latency clause of the proposed band is not established; the operator has not ratified the band |
| E36's verifier fixture passes unchanged | met: the pinned leg and the freeze gate |
| A checkpoint written while the witness is unreachable is marked not externally witnessed | met in the journey; see F8 for the label after a resume |
| Receipts export in a format another tool reads | met as inclusion-proof export (OD-5 A): torchwood reads it |
| Latency and disk growth stay within E36's baseline with witnessing on | **not established**: two of eight sessions, no report; hold 37.l stands |

**Rejected** (machine verdict): 37.9 is unfinished and one declared criterion has no result.

Operator, 2026-12-31:

- The verdict is not overridden. The operator ordered a replan so that the epic can close.
- Stories 37.0, 37.1 and 37.2 are approved. Stories 37.3, 37.4 and 37.5 wait for the fixes of A1 to A3.
- A1 to A5 are conditions of the v1.2.0 tag. `RELEASE-HOLDS.md` row 37.m records them.
- Later the same day the operator reduced this to F17 and F18 of A5. Witnessing ships as a preview, and the other fixes follow the tag.
- Later the same day the Requirements and Verification of 37.12 to 37.14 were approved.

## Open questions

- Which backfill bound does Epic 37 use (F25)?
- Is the `maos.audit-bundle.v2` reader still wanted in v1.2.0 (F20)?
- May an export ask a witness that is in backoff (F15)?
