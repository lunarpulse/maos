---
id: 0
type: story
title: "The golden fixture and the baseline exist before anything is built"
parent: epic-36-evidence-core
covers: [E36-REQ-01, E36-REQ-02, E36-REQ-31, E36-REQ-33, E36-REQ-71, E36-REQ-75, E36-REQ-78, E36-REQ-89, E36-REQ-90, E36-REQ-115, E36-REQ-116, E36-REQ-171, E36-REQ-216]
invariants: [INV-4, INV-7, INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, crates/maos-bench/benches/iac_throughput_nfr_perf_2.rs, docs/adr/ADR-072-audit-store-rotation.md]
after: ['35.1']
refined: true
hitl: false
risk: medium
---

# The golden fixture and the baseline exist before anything is built

## Description

Commits the baseline record and the golden fixture before any story builds on them, and runs the append-cost spike that can still change the design of the seven stories left as thin entries. A person re-runs the baseline and sees it reproduce, and sees the fixture gate fail a planted edit.

## Requirements

- **E36-REQ-01 — Baseline record first:** WHEN story 36.0 closes, the repository shall hold the baseline record: harness revision, workload, method, machine and results.
- **E36-REQ-02 — Golden fixture first:** WHEN story 36.0 closes, the repository shall hold the golden fixture: input bytes, expected verdicts for every case, and a manifest naming its revision.
- **E36-REQ-31 — Fixture content:** The golden fixture shall hold a checkpoint with Ed25519 signature lines, its inputs, and one expected verdict per case.
- **E36-REQ-33 — Freeze gate:** IF the frozen encoding changes without a new version id, or the kept previous fixture fails the dual-read test, THEN the `discipline` workflow shall fail.
- **E36-REQ-71 — Threshold case:** The golden fixture shall include a checkpoint with fewer valid signatures than the required count, expecting refusal.
- **E36-REQ-75 — Coverage cases:** The golden fixture shall include a retained-expired-retained sequence that passes, and an unexplained missing segment and an empty export that fail.
- **E36-REQ-78 — Scrub consistency case:** The golden fixture shall include a saved head, a lawful scrub and a fresh export that pass, and an unrelated row change that fails.
- **E36-REQ-89 — Golden freeze gate:** IF a commit changes golden inputs or verdicts after story 36.0 closes without a new version id, THEN the `discipline` workflow shall fail.
- **E36-REQ-90 — Count commits:** The benchmark harness shall count an append only after its database commit, on both revisions.
- **E36-REQ-115 — Ed25519 rules:** The standalone verifier and the Rust verifier shall require s below L, canonical R and A, the cofactorless check, and rejection of small-order keys.
- **E36-REQ-116 — One vector file:** WHEN CI runs, one Ed25519 vector file shall pass in the Python verifier and in the Rust dalek test.
- **E36-REQ-171 — REAL fixture case:** The golden fixture shall include the case `real_column_value`.
- **E36-REQ-216 — Resume fixtures:** The golden fixture shall include `resume_receipt_valid_exit_3`, `resume_receipt_bad_signature`, `resume_receipt_abandoned_unknown`, `resume_receipt_key_retired` and `abandoned_head_inconsistent_with_supplied_head`.

## Acceptance from the design

- The fixture shall hold positive and negative vectors for the envelope files outside the inventory, `nodes_sha256` and `gaps_sha256` (the empty list included), REAL values as `real_bits`, the raw 32-byte commitment field, and the leaf-count size with a leading gap (ids 1 to 100 gone, id 101 live: size 2).
- The fixture shall hold `oversize_total` and `line_too_long` as generated or sparse cases run with lowered limit flags, never as 128 GiB or 16 MiB files.
- The fixture shall hold a receipt from a key retired at a size below the row's leaf index, the unleafed-row edge (`pc = none`, `signed_at_size`), the backfill receipt under a retired key, exit 3 with `leaf_count_at_backfill` above 0 and no gaps, exit 0 on a fresh Host, a manifest with an unknown field, and `no_verified_rows`.
- The fixture shall hold one expected verdict for every case named in `contract.yaml`, section `fixture.cases`, with the producing author recorded as someone other than the 36.1 builder.
- The append-cost spike shall run with a second writer process and a pinned WAL reader present, drive a synthetic checkpoint cycle that writes salt rows, and record the effective `synchronous` and `secure_delete`.
- The spike shall alternate baseline and spike revisions in one session on the same machine and pass only if append P50, P99 and throughput are no worse than the larger of 10% and the baseline's run-to-run spread, checkpoint computation included.
- IF any spike measure fails, THEN the story shall stop 36.2A, 36.2B, 36.2B2 and 36.2D, report the result for an operator decision and design revision, and shall not silently adopt per-window salts or give up per-row shredding.
- The `discipline` workflow shall run an `xtask` commit-order check proving the 36.0 golden-set commit precedes every later epic implementation commit, and a planted reversed order shall fail.
- `generate.py` shall author the fixture independently of the Host checkpoint producer: it shall neither invoke nor import the producer nor share its implementation, and the story shall record the generator's author and method before the fixture is frozen.
- The story shall record a grep of every writer of `from_spirit_id`, `to_spirit_id` and `correlation_id` before the fixture freezes; a column found to carry a principal id moves inside the shredded commitment.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-7` (no drift from the objectives), `INV-8` (golden sets first), `INV-10` (compatibility)
- Must not change: Host behaviour: this story changes the benchmark harness, the fixture directory, the baseline record and one `xtask` gate, and no production code path.
- Must not change: The fixture after this story closes: a later story that needs a different byte adds a new version directory and keeps the previous one.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-01, E36-REQ-90 | Run the file-backed harness on the baseline revision five times | `docs/testing/e36-audit-baseline.md` holds harness revision, commit hash, machine (CPU, disk, kernel), toolchain, command lines, all five results with spread, bytes per row live and after a forced rotation, the disk-bound formula and the effective `synchronous`, journal mode and `secure_delete`; appends counted after their database commit | Re-run the recorded command line; compare with the record |
| E36-REQ-02, E36-REQ-31 | Inspect `crates/maos-eval/fixtures/evidence-core-v1/` | `manifest.json` names the revision; `inputs/`, `expected/`, `generate.py` and `README.md` exist; one expected verdict per case in `contract.yaml` `fixture.cases`; Ed25519 signature lines present | Run `generate.py`; `git diff --exit-code` on the directory |
| E36-REQ-71, E36-REQ-75, E36-REQ-78, E36-REQ-171, E36-REQ-216 | Look up the named cases | `threshold_two_with_one_key`, `retained_expired_retained`, `unexplained_missing_segment` and `empty_log`, the scrub-consistency pair, `real_column_value` and the five resume cases each carry the expected verdict | Manifest case list against the contract case list |
| E36-REQ-33, E36-REQ-89 | Change one input byte with no new version directory; remove the previous directory; break its dual-read test | `cargo xtask check-fixture-frozen` fails and names the cause each time and passes on the clean tree; the commit-order check fails a planted reversed order | Planted-edit and planted-reversed-order negative runs |
| E36-REQ-115, E36-REQ-116 | Run the one Ed25519 vector file in the Rust dalek test | RFC 8032 section 7.1, CCTV edge vectors, bit flips and length cases return the expected verdicts | `cargo test` for the dalek vector test |
| Spike | Paired run, second writer plus pinned WAL reader, synthetic cycle writing salt rows | Recorded P50, P99, throughput, effective `synchronous` and `secure_delete`, and a pass or fail against the larger of 10% and the baseline spread; a fail stops 36.2A, 36.2B, 36.2B2 and 36.2D until the design is revised | Alternating paired runs in one session |

Verify: From a clean checkout run `cargo xtask check-fixture-frozen` (passes), change one byte in one file under `crates/maos-eval/fixtures/evidence-core-v1/inputs/` (fails and names the file), revert it, then run the command line printed in `docs/testing/e36-audit-baseline.md` and see the results fall within the recorded spread.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-1--what-a-leaf-commits-to-ad-25 (C-1, AD-25)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-2--tree-store-cycle-backfill-and-append-path-cost-ad-26 (C-2, AD-26)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (fixture, frozen_at_exit, retention.baseline_record)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#instrumentation (the baseline, regression bounds)

## Notes

- Name in the PRD and the design: story 36.0.
- Assumption (OD-10, 2026-12-23): the baseline and every paired run take place on the development workstation, and the baseline record names its CPU, disk and kernel. This is an assumption, not a decision; the operator can change the machine (a dedicated self-hosted runner, or a shared CI runner with paired runs only) before this story lands. OD-10 does not hold this story.
- Assumption: the fixture author is a different builder or session from the 36.1 builder (design story map, row 36.0), so the verifier cannot choose inputs that match itself (INV-8).
- Assumption: the Python half of the shared Ed25519 vector file (E36-REQ-116) passes when story 36.1 lands; this story commits the vector file and the Rust half.
- If the spike fails its bound, 36.2A, 36.2B, 36.2B2 and 36.2D stop until the design is revised and the operator rules. The lever the design names is a per-window salt key that gives up per-row shredding (design C-2); only that revision may adopt it. The seven thin entries stay `refine = true` for the same reason.
- Decision (Winston, architect, 2026-12-23; design v1.4.0): the pre-freeze gate of this story came back positive. `correlation_id` is derived from the forgotten principal (the forget replay key) and from the acting operator (the ask replay key); `from_spirit_id` and `to_spirit_id` can hold a peer-supplied alias the Host never configured, and `intent` a peer-supplied string, on consent denial rows; `capability_token` can hold presented bytes on a failed verification. All five columns move inside the commitment; `intent` and `capability_token` by architect decision beyond the three columns the gate named. The fixture is written to design v1.4.0 and contract v1.4.0: `row_v1` holds seven clear fields and the 32-byte commitment; a row record is a salt record or a `pc` record; `generate.py` reproduces the contract's check vector (`leaf_and_tree.check_vector`) and stops on a disagreement; the cases of `fixture.cases_added_v1_4_0` and the byte forms of `encodings` apply. Version ids stay at v1 because nothing was issued under the earlier layout. The acceptance line above that names three columns is met by this result.
- Decision (Winston, architect, 2026-12-24; design v1.4.1): the fixture does not freeze at 120 cases. Contract v1.4.1 rules on the 24 readings of the fixture README and on the blind review: 29 cases are added (`fixture.cases_added_v1_4_1`, 149 in all), 22 expected files change (`fixture.expectations_changed_v1_4_1`), every case is one run (`commitment_check_vector_pc` replaces the companion run), four trust files and the manifest projection vector set are added, and the README's readings section points to the contract keys instead of stating readings. The fixture is regenerated to contract v1.4.1 and reviewed blind once more before it freezes.
