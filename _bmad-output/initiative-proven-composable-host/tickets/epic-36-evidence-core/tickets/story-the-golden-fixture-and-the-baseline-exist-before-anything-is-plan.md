---
title: 'The golden fixture and the baseline exist before anything is built'
type: feature
ticket: 0
created: '2026-12-23'
status: built
baseline_revision: '1e7349fbeaff044611df923da0445efa65fd1aed'
route: full
route_source: pinned
risk: high
review: thorough
review_source: pinned
lenses_ran: [measurement, gate, fixture-contract, intent]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md
  - crates/maos-bench/benches/iac_throughput_nfr_perf_2.rs
  - docs/adr/ADR-072-audit-store-rotation.md
warnings: [oversized]
deferred: []
---

<intent-contract>

## Intent

**Traces:** E36-REQ-01, E36-REQ-02, E36-REQ-31, E36-REQ-33, E36-REQ-71, E36-REQ-75, E36-REQ-78, E36-REQ-89, E36-REQ-90, E36-REQ-115, E36-REQ-116, E36-REQ-171, E36-REQ-216, INV-4, INV-7, INV-8, INV-10

**Problem:** Epic 36 freezes a leaf, note, receipt and bundle format and promises unchanged append cost. Neither a golden sample made by someone other than the verifier's builder nor a measured baseline exists, so later stories could choose inputs that match themselves or lose performance unseen.

**Approach:** Commit an independently authored golden fixture with one expected verdict for every case of the contract, gates that freeze it and prove it came first, one Ed25519 vector file with its Rust half, a file-backed baseline record, and a paired append-cost spike that can still change the design.

## Boundaries & Constraints

**Always:** INV-4 verifiable offline; INV-7 no drift from the objectives; INV-8 golden sets first; INV-10 compatibility. The generator neither invokes nor imports the Host producer. No measured number is written that was not measured.

**Never:** No production code path changes; a spike that needs adapter access ships as a patch, not as code. No verifier (36.1), no `maos-tlog` crate (36.2-A), no signature type (36.2-C). A failed spike is not worked around: it stops 36.2A, 36.2B, 36.2B2 and 36.2D.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| E36-REQ-01, -90 | Baseline | Five file-backed runs, second writer and pinned reader | Record holds revision, machine, toolchain, commands, results, spread, bytes per row, pragmas, disk formula; appends counted after their commit | Counted appends differ from rows in the database: run fails |
| E36-REQ-02, -31 | Fixture content | `evidence-core-v1/` | `manifest.json`, `inputs/`, `expected/`, `generate.py`, `README.md`; one verdict per contract case | `generate.py --check` names a differing file |
| E36-REQ-71, -75, -78, -171, -216 | Named cases | Case list of the manifest | Every case of `contract.yaml` `fixture.cases` present with its verdict | A missing case fails the fixture check |
| E36-REQ-33, -89 | Frozen bytes edited | One byte changed; previous version removed; dual-read broken; register edited with the fixture | `check-fixture-frozen` fails and names the cause | Missing history fails closed |
| INV-8 | Order reversed | An epic commit that does not descend from the golden commit | The order check fails and names the commit | Same |
| E36-REQ-115, -116 | Ed25519 vectors | One vector file | The Rust dalek test returns every expected verdict | The failing id is named |
| Spike | Paired runs | Baseline and spike binaries alternating | Pass or fail for P50, P99, throughput against max(10%, spread) | Zero windows committed is an error |

</intent-contract>

## Code Map

- `crates/maos-iac/src/adapter/transparency_log.rs` -- append path (`:1645-1890`), opener (`:1116-1202`), `FairMutex inner` (`:846`); read only
- `crates/maos-iac/src/adapter/transparency_log/rotation.rs` -- `rotate_through`, `install_segment_sealer`; read only
- `crates/maos-bench/benches/iac_throughput_nfr_perf_2.rs` -- in-memory ancestor of the harness; keep as is
- `xtask/src/check_outbound_sites.rs`, `xtask/src/check_kernel_baseline.rs` -- gate pattern to follow
- `.github/workflows/discipline.yml` job `xtask-gates` -- enrolment and `fetch-depth: 0`
- `crates/maos-audit` -- owns `ed25519-dalek`; the vector test lives in its `tests/`

## Tasks & Acceptance

**Execution:**
- [x] `arch-epic-epic-36-evidence-core/` -- design v1.4.0: columns that can carry a principal id move inside the shredded commitment; byte-exact gaps filled -- the pre-freeze gate came back positive
- [x] `crates/maos-eval/fixtures/evidence-core-v1/` -- generator, inputs, expected verdicts, manifest, README -- the golden set
- [x] `crates/maos-eval/fixtures/evidence-core-v1/inputs/crypto/ed25519-vectors.json`, `crates/maos-audit/tests/ed25519_vectors_36_0.rs` -- one vector file and its Rust half
- [x] `xtask/src/check_fixture_frozen.rs`, `xtask/frozen-fixtures.toml`, workflow and register wiring -- freeze and commit-order gate
- [x] `crates/maos-bench` harness, `docs/testing/e36-append-cost-spike.patch` -- baseline and spike
- [x] `docs/testing/e36-audit-baseline.md` -- measured record, spike verdict, column-writer trace

**Acceptance Criteria:**
- E36-REQ-02: WHEN `generate.py --check` runs on a clean tree, it shall find every byte equal and every contract case present once.
- E36-REQ-33: WHEN one byte under `inputs/` changes, `cargo xtask check-fixture-frozen` shall fail and name the file.
- E36-REQ-89: IF a commit changes a frozen fixture together with its register row, THEN the gate shall fail.
- INV-8: IF an epic implementation commit does not descend from the golden commit, THEN the gate shall fail.
- INV-10: The diff shall change no file under `crates/*/src` other than the harness in `maos-bench`.

## Implementation Notes

- 2026-12-23: orchestrated build. Slices have separate authors: design revision (Winston), fixture (Murat), gates, harness and vectors (Amelia). None of them may build story 36.1.
- 2026-12-23: the column-writer trace came back positive. `correlation_id` is derived from the forgotten principal by the forget and ask replay keys; `from_spirit_id` and `to_spirit_id` can hold a peer-supplied name on consent denial rows; `intent` can hold a peer-supplied string; `capability_token` can hold presented bytes on a failed verification. The design's own rule moves such a column inside the shredded commitment before the freeze.
- 2026-12-23: the operator started this story with the workstation assumption (OD-10) stated.
- 2026-12-24, **the spike verdict is FAIL** (`docs/testing/e36-audit-baseline.md` section 6; run data `docs/testing/e36-paired-run.json`, a copy of `target/e36/paired-run.json`; commit `98d677e7`, 5 pairs, 25 runs, 357 minutes). `steady` (cycle every 10 s) passes: paired regression P50 -3.6%, P99 -4.9%, throughput -5.8%. `backfill` at the 20 ms window gap fails all three: paired +24.1%, +41.0%, +20.0% against the 10% limit. `backfill@200` (information, same session) stays inside every bound: medians +2.1%, +18.3%, +7.0% against allowed 35.3%, 80.5%, 46.7%; paired -1.0%, +6.9%, +1.7%. By the story's rule this stops 36.2A, 36.2B, 36.2B2 and 36.2D for an operator decision and a design revision.
- 2026-12-24, **the machine was not quiet.** The 1-minute load average ran from 1.55 to 23.57 on 32 logical CPUs and the baseline's spread was 33 to 88% (steady 37.0%, 88.0%, 54.2%). The plain rule alone (median against median, bound max(10%, spread)) would have passed `backfill` at 20 ms (+26.8%, +31.7%, +22.7% against 35.3%, 80.5%, 46.7%). The paired condition, added before the session (median of the five per-pair regressions at most 10%, neighbouring runs cancel the drift), is what fails it. Median windows per run: 24,493 at 20 ms and 4,251 at 200 ms (window 1,024 rows).
- 2026-12-24, the five steady baseline runs are the story's five baseline runs (committed 126.4/s median, P50 31.68 ms, P99 46.61 ms). Bytes per row: live 644.0 baseline, 669.4 spike; after rotation 587.1 and 612.5. Disk-bound constants and a worked total (90.5 GB at 1,000,000 rows/day, 90 keep days, 30 rotate days) are in the record, section 5.
- 2026-12-24, **tool trap.** In this session the spike counters sit under `interference.spike` in each run report, not under `spike`, so the tool's own "Spike work" table printed NaN. The record's medians were read from `interference.spike`. The patch file was not altered: its digest (sha256 `470687a6...`) identifies the measured build.
- 2026-12-24, planted red of `cargo xtask check-fixture-frozen`: one space appended to `inputs/cases/abandoned_head_inconsistent_with_supplied_head/bundle/consistency.json` gave exit 1 in 0.40 s with `file-changed ... 312 bytes, sha256 dc2b2c91... on disk; 311 bytes, sha256 9d12b813... in the manifest` and `FAILED (1 finding(s))`; restored, the gate PASSED.
- 2026-12-24, fixture verification: 30 wrong-verifier mutations each fail a case. An independent blind verifier, and later the real verifier of story 36.1, both match 166 of 166 cases, neither having read the generator.
- 2026-12-24, before the freeze a third review of the 36.1 verifier found contract clauses no case reached. Contract v1.5.1 rules on them and 14 cases were added (180 cases, 1086 files); no byte of the first 166 cases changed. The 36.1 verifier, whose author never opened the generator, returns the expected verdict for 180 of 180 cases and 99 of 99 vectors.
- 2026-12-24, CI run 51488442251 was green on commit `e64c3037` after one rerun. The first attempt failed two pidfd/OOM timing tests in the same minute: one is a recurring recorded flake, the other had no earlier record.
- Decision (operator, 2026-12-24): OD-15 A on the FAIL: backfill windows start at least 200 ms after the previous window ended (17M rows about an hour, 56M about four hours); steady catch-up stays 20 ms; the figures hold for the measured machine and load only; 36.2-D re-measures on the real implementation with the committed rule and a failure there stops that story.

## Plan Change Log

## Review Triage Log

Four lenses ran: measurement, gate, fixture contract, intent. Evidence the lenses worked from:

| Lens | Evidence recorded |
|---|---|
| measurement | Spike verdict FAIL with the paired condition deciding; two earlier sessions rejected in the record (section 6); the `interference.spike` NaN trap read around; every figure in the record computed from the run JSON |
| gate | Planted red of `check-fixture-frozen` (exit 1, 0.40 s, file named, sizes and digests stated), restored and PASSED; CI run 51488442251 green on `e64c3037` after one rerun (two timing tests, one a recorded flake) |
| fixture contract | 30 wrong-verifier mutations each fail a case; blind verifier and the real verifier of 36.1 match 166 of 166 cases |
| intent | Acceptance criteria and the "no measured number that was not measured" rule checked against the record: no `TO BE MEASURED` remains |

## Design Notes

The rule for the spike verdict is fixed before any run: both loads (`steady`, a cycle every 10 s; `backfill`, windows at the 20 ms cadence without pause) must keep P50, P99 and throughput within max(10%, baseline spread), taken as medians of five alternating pairs.

The register, not the fixture's own manifest, is what freezes: a manifest can be regenerated together with an edited file, so the gate also compares the register row with every ancestor commit in which it was frozen.

## Auto Run Result

Status: built

- Summary: the golden fixture, its freeze and order gates, the Ed25519 vector file and the baseline harness with the spike patch exist, and the baseline record is filled. The append-cost spike verdict is FAIL (`backfill` at the 20 ms window gap fails the paired condition on P50, P99 and throughput), which design v1.5.0 answers with a 200 ms gap (operator, OD-15 A); 36.2-D re-measures the real implementation.
- Files changed in the closing step: `docs/testing/e36-audit-baseline.md` (every `TO BE MEASURED` replaced, verdict table, spike work, second writer table, known gaps); `docs/testing/e36-paired-run.json` (copy of `target/e36/paired-run.json`, sha256 `d428871e...`); this plan.
- Review: four lenses ran (measurement, gate, fixture contract, intent); the evidence is in the Review Triage Log. Patches applied, deferred items and rejected findings are not itemised in this entry. Follow-up review recommended: `false`.
- Verification performed: planted red and restore of `check-fixture-frozen` (exit 1 in 0.40 s, then PASSED); 30 wrong-verifier mutations each fail a case; blind verifier and the real 36.1 verifier match 166 of 166 cases, the real one also the 180 cases of the frozen set; CI run 51488442251 green on `e64c3037` after one rerun (two timing tests, one a recorded flake); the paired run (25 runs, FAIL). The record's figures were computed from the run JSON by a script.
- Residual risks: the spike FAIL is ruled (OD-15 A, 2026-12-24); the machine was not quiet during the measurement (load average to 23.6 on 32 CPUs), so absolute numbers inform only and the paired condition decides; the driver recorded one dirty file at the start of the session without its name; the operator's ruling on the FAIL is OD-15 A, 2026-12-24.

## Verification

**Commands:**
- `python3 crates/maos-eval/fixtures/evidence-core-v1/generate.py --check` -- expected: exit 0
- `cargo run -p xtask --locked -- check-fixture-frozen` -- expected: exit 0; a planted byte: non-zero and the file named
- `cargo nextest run -p xtask --locked check_fixture_frozen` -- expected: pass
- `cargo nextest run -p maos-audit --locked --test ed25519_vectors_36_0` -- expected: pass
- the baseline command line of `docs/testing/e36-audit-baseline.md` -- expected: results inside the recorded spread
- `cargo run -p xtask --locked -- prepush` -- expected: exit 0
