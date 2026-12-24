---
title: 'The golden fixture and the baseline exist before anything is built'
type: feature
ticket: 0
created: '2026-12-23'
status: in-progress
baseline_revision: '1e7349fbeaff044611df923da0445efa65fd1aed'
route: full
route_source: pinned
risk: high
review: thorough
review_source: pinned
lenses_ran: []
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
- [ ] `arch-epic-epic-36-evidence-core/` -- design v1.4.0: columns that can carry a principal id move inside the shredded commitment; byte-exact gaps filled -- the pre-freeze gate came back positive
- [ ] `crates/maos-eval/fixtures/evidence-core-v1/` -- generator, inputs, expected verdicts, manifest, README -- the golden set
- [ ] `crates/maos-eval/fixtures/evidence-core-v1/inputs/crypto/ed25519-vectors.json`, `crates/maos-audit/tests/ed25519_vectors_36_0.rs` -- one vector file and its Rust half
- [ ] `xtask/src/check_fixture_frozen.rs`, `xtask/frozen-fixtures.toml`, workflow and register wiring -- freeze and commit-order gate
- [ ] `crates/maos-bench` harness, `docs/testing/e36-append-cost-spike.patch` -- baseline and spike
- [ ] `docs/testing/e36-audit-baseline.md` -- measured record, spike verdict, column-writer trace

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

## Plan Change Log

## Review Triage Log

## Design Notes

The rule for the spike verdict is fixed before any run: both loads (`steady`, a cycle every 10 s; `backfill`, windows at the 20 ms cadence without pause) must keep P50, P99 and throughput within max(10%, baseline spread), taken as medians of five alternating pairs.

The register, not the fixture's own manifest, is what freezes: a manifest can be regenerated together with an edited file, so the gate also compares the register row with every ancestor commit in which it was frozen.

## Verification

**Commands:**
- `python3 crates/maos-eval/fixtures/evidence-core-v1/generate.py --check` -- expected: exit 0
- `cargo run -p xtask --locked -- check-fixture-frozen` -- expected: exit 0; a planted byte: non-zero and the file named
- `cargo nextest run -p xtask --locked check_fixture_frozen` -- expected: pass
- `cargo nextest run -p maos-audit --locked --test ed25519_vectors_36_0` -- expected: pass
- the baseline command line of `docs/testing/e36-audit-baseline.md` -- expected: results inside the recorded spread
- `cargo run -p xtask --locked -- prepush` -- expected: exit 0
