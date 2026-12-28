---
id: 14
type: story
title: "The crash and model report is a release subject the current verifier accepts"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R15]
okrs: [OKR-7, OKR-1]
invariants: [INV-4, INV-6]
context: [packaging/verify-release.py, packaging/release-evidence.py, .github/workflows/release.yml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml]
after: [9, 10, 11, 13, '36.7']
refined: true
hitl: false
risk: medium
---

# The crash and model report is a release subject the current verifier accepts

## Description

Builds the producer of the crash and model report and makes it a release subject the current offline verifier accepts. `maos-okr-report.json` aggregates the crash suite, trace, model and mutant, policy, erasure, restore and kernel-ledger results and their limits; it is added to the committed subject inventory (`packaging/release-subjects.json`) under E36's existing recipe class (provenance, no SBOM) unless story 36.7's owner adds a report class, listed in `SHA256SUMS-packages` and signed by the release key. `packaging/verify-release.py` and `release-dry-run --evidence` accept it offline and fail on a one-byte change, a missing companion or an unclassified report. The report names the release key's algorithm and carries the `crash-points` caveat. It is not signed with E36's evidence key.

## Requirements

- **R15 (43.14; INV-4, INV-6):** The crash and model report shall be a release subject that the current offline release verifier accepts and that fails on any change, naming its signing algorithm and its limits.

## Acceptance from the design

- **Producer.** A command (an xtask subcommand or a script under `packaging/`, builder's choice) reads the result files of the crash suite (the evaluator's report), the trace check, the model and mutant run, the policy gate cases, the erasure and restore cases and the kernel ledger, and writes `maos-okr-report.json`. Every section lists its result, its source file digest and its limits; a missing result file is a producer failure, never an empty section.
- **Report contents.** The denominator (committed ids), acknowledged ids, committed-but-not-acknowledged ids, outcomes by code, deliveries per attempt, boundaries exercised, mutant results, trace conformance, the erasure, restore and policy results, the kernel delta, and the limits of each (what the model, trace check and suite do not prove).
- **Subject.** `maos-okr-report.json` is entered in `packaging/release-subjects.json` as a subject of step `packages` with class `recipe`, so it gets provenance and no SBOM, unless story 36.7's owner adds a report class (then this story consumes it); it is listed in `SHA256SUMS-packages` with its companion and signed by the release key. An unclassified subject fails the dry run.
- **Offline acceptance.** `python3 packaging/verify-release.py --directory dist --pubkey ... --require-evidence` and `cargo xtask release-dry-run --evidence` accept the report with no network: sums signature, subject digest, companion listing and statement digests.
- **Failures.** A one-byte change to the report, a missing companion and an unclassified report subject each fail the verifier or the dry run.
- **Algorithm and limits named.** The report names its signing algorithm, the release key's (Ed25519, as `verify-release.py` checks), and states that it is not signed by the E36 evidence key, which refuses cross-use. It states that the suite binary carries the `crash-points` feature and the shipped binary does not.
- **Shipped-binary check.** The check from 43.2 that the shipped binary has no crash-point symbol is included in the report as a section with its result.
- **Workflow.** The release workflow builds the report before it signs `SHA256SUMS-packages` and the verification step that fails the release before publishing already covers it.

## Crash hooks and frozen cases

This story declares no crash-point hook and turns no frozen case green; it only aggregates results.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-6` (no gaps in implementation)
- Must not change: E36's release-evidence contract: the verifier, the two sums files and the subject classes; this story adds one subject or consumes a class 36.7's owner adds.
- Must not change: `SHA256SUMS` (binaries): the report is a package-step subject.
- Must not change: The evidence key: never used to sign the report.
- Must not change: The frozen fixture, the evaluator and the kernel.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R15 (accepted) | Build a release in dry run with the report; run `verify-release.py --require-evidence` and `release-dry-run --evidence` | Both accept offline; the report is listed in `SHA256SUMS-packages` with its provenance companion | Dry-run and verifier runs (`test_release_evidence_36_7.py` pattern). Planted red: omit the report from the sums: the verifier fails |
| Req R15 (tamper) | Change one byte of the report after signing | `verify-release.py` fails on the subject digest | Planted edit. Planted red is the check itself |
| Req R15 (companion) | Remove the report's provenance companion | The verifier and the dry run fail naming the missing companion | Planted edit. Planted red is the check itself |
| Req R15 (unclassified) | Add the report file to `dist` with no inventory entry | The dry run fails (unclassified subject) | Planted edit. Planted red is the check itself |
| Req R15 (contents) | Read the report | Every section of the list is present with result, source digest and limits; the signing algorithm and the crash-points caveat are named | Schema test over the report. Planted red: drop a section: the schema test fails |
| Req R15 (missing input) | Delete one result file the producer reads | The producer fails and writes no report | Test. Planted red: emit an empty section: the test fails |
| Req R15 (no evidence key) | Search the producer and workflow for the evidence key | Not referenced; the report's signer is the release key | Source check. Planted red: sign with the evidence key: the check fails |
| Req R15 (shipped binary) | Plant a crash-point symbol in the shipped binary | The report's binary section fails and the producer exits non-zero | Test. Planted red is the check itself |

Verify: Run the release dry run with `--evidence` and `verify-release.py --require-evidence` and see the report accepted offline; change one byte, remove its companion, or drop it from the inventory and see each fail; read the report and see its sections, limits, signing algorithm and crash-points caveat.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `packaging/release-subjects.json` (schema `maos.release-subjects.v1`; steps `binaries` and `packages`; recipe subjects at the end, for example `{step: packages, class: recipe, name: maos.rb}`): the entry to add.
- `packaging/release-evidence.py` (`DEFAULT_INVENTORY`, the inventory validator at `:90-100`, `check` and generation commands), `packaging/verify-release.py:372` `verify_evidence`, `:386` `verify`, `:441` `main` (`--require-evidence` demands both sums files), `packaging/test_release_evidence_36_7.py` and `packaging/test_release_20_2.py`: the generator, verifier and their tests.
- `xtask/src/main.rs:825` `ReleaseDryRun` (flags include `--evidence` and `--evidence-phase`), `.github/workflows/release.yml:395-430` the package-step evidence generation, the signing of `SHA256SUMS-packages` and the offline verification step that fails the release before publishing.
- `crates/maos-eval/src/bin/task_crash_eval.rs` (its report is an input), `docs/formal/` (model and mutant results, story 43.1), `xtask/src/kloc_check.rs` (the kernel ledger, `kernel_ceiling` and `run`), the policy gate cases (43.12 and 43.13) and the erasure and restore results (43.10 and 43.11): the inputs.
- E36 `contract.yaml` `release_evidence` (recipe class, companions, sums files) and `evidence_subkey` (cross-use refused): the binding rules.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#14-release-journey-4315
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (release.report_subject)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (release_evidence, evidence_subkey)

## Notes

- Depends on E36 contract v1.4.2 and story 36.7. If E36 prefers a dedicated report class, that change is E36's and this story consumes it.
- Decision rule from the entry: if E36 (story 36.7's owner) prefers a dedicated report class, that change is E36's and this story consumes it; until then the recipe class is used. Depends on E36 contract v1.4.2 and story 36.7 (already merged in this tree: `packaging/release-evidence.py` and its tests exist).
- Open, for the architect (Sofia, 2026-12-25): the crash suite and the policy cases run in CI jobs, while `release.yml` builds and signs packages in a separate job. The report must be produced where the results exist. Proposed: the release job consumes the result files as artifacts of the `discipline` run on the same revision and the producer verifies each file's digest against that run's summary; the alternative, re-running the suite inside the release job, is slower and not proposed. The builder confirms which artifacts the discipline workflow can hand over.
- The report does not contain the 43.15 journey's own result: 43.15 verifies the report and records its own verdict, so there is no cycle.
- The `crash-points` feature caveat is a limit, not a defect: the suite runs a different binary from the shipped one, and the report says so in words and in the symbol check.
