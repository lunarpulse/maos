---
id: 0
type: story
title: "The anchor golden set, the pin of E36's fixture and the fixture-unchanged gate exist before any code"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-01]
okrs: [OKR-2]
invariants: [INV-4, INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, crates/maos-eval/fixtures/evidence-core-v1, tools/verify-evidence/verify.py, tools/verify-evidence/tests/run_fixture.py, xtask/src/check_fixture_frozen.rs, xtask/frozen-fixtures.toml, .github/workflows/discipline.yml]
after: ['36.5']
refined: false
hitl: true
risk: high
---

# The anchor golden set, the pin of E36's fixture and the fixture-unchanged gate exist before any code

## Description

Freezes the golden set `evidence-anchor-v1` (vectors, Host scenarios, verifier cases, hostile inputs) and the pin of E36's `evidence-core-v1`, and builds the gate that proves E37 changes none of E36's verdicts, before any E37 code exists. Every later story is red against this set first (INV-8), and a person can break one byte of E36's fixture or one E36 verdict and watch the gate fail by name.

## Requirements

- **E37-REQ-01a — Set before code:** WHEN story 37.0 closes, the repository shall hold `crates/maos-eval/fixtures/evidence-anchor-v1/` with a `maos.golden-fixture.v1` manifest, inputs, one expected verdict per case and a generator, committed before any commit that implements stories 37.1 to 37.11.
- **E37-REQ-01b — Register and freeze:** The story shall add a `frozen` row for `evidence-anchor-v1` to `xtask/frozen-fixtures.toml` with its tree digest, every `dual_read` reader and an `[[epic_order]]` rule for the E37 subject pattern and implementation paths.
- **E37-REQ-01c — Cases the design names:** The fixture shall hold every case of `contract.yaml` section `fixture.case_groups` selected for the operator's rulings: both cosignature types, witness request and response vectors, the Host scenario table, offline-file cases, quorum, freshness, truncated-tail, downgrade and inclusion-proof cases, hostile inputs and air-gap cases.
- **E37-REQ-01d — Hard Host scenarios:** The Host scenario table shall include a log cut back to a witnessed head, a name that never resolves, a witness answering 409 for ever, and one black-holed witness among two.
- **E37-REQ-01e — Independent author:** The generator shall be written by someone other than the builder of 37.6 and 37.7, shall not import or share source with the Host or the verifier, and the story shall record author and method before the freeze.
- **E37-REQ-01f — Second implementation:** The cosignature vectors shall agree with torchwood and the ML-DSA-44 vectors with the NIST ACVP `sigVer` set, and a case on which the generator and the second implementation disagree shall fail the freeze.
- **E37-REQ-01g — E36 pin:** The fixture shall record the tree digest of `evidence-core-v1` and the sha256 of `verify.py` and of the Rust note writer at E36's exit commit as recorded by 36.5.
- **E37-REQ-01h — E36 verdicts unchanged:** WHEN the current `verify.py` runs every case of `evidence-core-v1`, it shall return the E36 verdict under Python 3.9 and 3.12 in the no-network clean-room job.
- **E37-REQ-01i — Old verifier reads new bundles:** WHEN the E36 verifier at its exit commit reads a bundle whose note carries cosignature lines, it shall return the Host-only verdict.
- **E37-REQ-01j — Witness text stays honest:** WHEN no witness policy is supplied, `verify.py` shall print `not externally witnessed` and no other witness text.
- **E37-REQ-01k — Frozen gate:** IF a commit changes an `evidence-anchor-v1` file or a pinned E36 byte without a new version directory, THEN `cargo xtask check-fixture-frozen` shall fail and name the file.
- **E37-REQ-01l — Record:** The story shall record the sha256 of each C2SP page text read and the differences between tlog-witness v1.0.0 and v1.1.0.

## Acceptance from the design

- The case list shall follow the operator's rulings of 2026-12-25: OD-1 A (litewitness vectors and one recorded public-run transcript slot), OD-2 E (ML-DSA-44 verification cases, none for Host signing), OD-5 A (tlog-proof cases under the name inclusion-proof export).
- The Host scenario table shall be frozen with the verifier cases; a correction is a new version directory and an explicit regrade.
- The `evidence-clean-room` job currently loops over `crates/maos-eval/fixtures/evidence-core-v*/` (the loop is `discipline.yml:3556`, the job `:3513`); the story shall extend it to the new fixture with a runner that compares the added verdict keys, and shall not widen E36's five compared keys (`run_fixture.py` `KEYS`).
- The story shall record how the E36 exit commit's verifier is obtained (a `git show` of the pinned commit, sha256-checked) and shall not vendor a second copy of E36's fixture.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-8` (golden sets first), `INV-10` (compatibility)
- Must not change: any byte under `crates/maos-eval/fixtures/evidence-core-v1/` or its register row; E36's gate rules.
- Must not change: Host behaviour. This story adds a fixture directory, a register row, a runner, workflow steps and a gate, and no production code path.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E37-REQ-01a, E37-REQ-01c, E37-REQ-01d | Inspect `crates/maos-eval/fixtures/evidence-anchor-v1/` and its manifest | One expected verdict per manifest case, the four hard Host scenarios present, the case list equal to `fixture.case_groups` for the rulings | Runner prints every case id and the digest of `evidence-core-v1` |
| E37-REQ-01b, E37-REQ-01k | Edit one byte of any input or expected file; commit a fixture change after the freeze | `cargo xtask check-fixture-frozen` fails and names the file or commit | Planted red |
| E37-REQ-01e, E37-REQ-01f | Disagree one generated vector with torchwood or ACVP | The freeze check fails on that case | Planted red |
| E37-REQ-01g | Change the recorded `e36_fixture` pin; edit one byte of an E36 file | The gate fails by name | Planted red |
| E37-REQ-01h, E37-REQ-01j | Edit `verify.py` to reclassify `earlier_size_larger` as `truncated_tail`, or to print witness text without a policy | The clean-room job fails on the E36 case | Planted red |
| E37-REQ-01i | A cosigned bundle read by the E36 verifier at its exit commit | The Host-only verdict; a planted Rust note-writer change that moves one fixture byte fails | Planted red |
| E37-REQ-01l | Read the record | Hashes of every page and the v1.0.0 to v1.1.0 differences | Review |

Verify: From a clean checkout run `cargo xtask check-fixture-frozen` (passes, `evidence-core-v1` unchanged), then edit one byte of one E36 file and one `evidence-anchor-v1` file in turn (each fails and names the file), revert, and read the clean-room log showing every E36 and E37 case under Python 3.9 and 3.12.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md, sections Done when, Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#8-seam-w5-offline-verification-by-verifypy
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#9-seam-w6-the-truncated-tail
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml (fixture, specs)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-10, AD-12)
- spec — https://c2sp.org/tlog-cosignature@v1.1.0 (read 2026-12-25)
- spec — https://c2sp.org/tlog-witness@v1.1.0 (read 2026-12-25)
- vectors — https://github.com/usnistgov/ACVP-Server/tree/master/gen-val/json-files/ML-DSA-sigVer-FIPS204 (listed 2026-12-25)
- tool — https://github.com/FiloSottile/torchwood/blob/main/cosignature.go (read 2026-12-25)

## Notes

- Decided by the operator, 2026-12-25: OD-1 A, OD-2 E, OD-5 A and OD-8 B. None of the four holds this story any more; the case list is selected for them.
- Code anchors (worktree `/mnt/build/wt/36.6`, HEAD 5af52a76): the gate is `xtask/src/check_fixture_frozen.rs` (freeze rules in the header `:1-26`, `MANIFEST_SCHEMA` `:37`, `run` `:1056`); the register `xtask/frozen-fixtures.toml` holds the `evidence-core-v1` row with its `dual_read` argvs and the E36 `[[epic_order]]` rule; the clean-room job is `discipline.yml:3513`, with the Python images pinned at `:3521-3522`; `run_fixture.py` compares the five keys `exit, classes, counts, payload_states, resumed` and a verdict carries `witness` and `freshness` fields already.
- Assumption: E36's `[[epic_order]]` `implementation_paths` already include `tools/verify-evidence`, so E37 verifier commits are descendants of the E36 golden commit by that rule; E37 adds its own rule for `crates/maos-tlog/src/witness.rs` and the other new paths.
- The E36 exit commit is recorded by story 36.5; this story starts after it and does not pick one.
- The first appearance of a public-witness transcript is a recorded slot only: the real run belongs to 37.10 (OD-1 A).
