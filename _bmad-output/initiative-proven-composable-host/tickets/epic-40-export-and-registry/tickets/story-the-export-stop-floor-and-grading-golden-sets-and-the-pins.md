---
id: 0
type: story
title: "The export, stop, floor and grading golden sets and the pins are frozen before any code"
parent: epic-40-export-and-registry
covers: [E40-REQ-01]
okrs: ["OKR-3"]
invariants: ["INV-4", "INV-8", "INV-10"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-registry/src/yank_auth.rs, crates/maos-eval/fixtures, xtask/frozen-fixtures.toml, tools/verify-evidence]
after: []
refined: false
hitl: true
risk: medium
---

# The export, stop, floor and grading golden sets and the pins are frozen before any code

## Description

Commit the versioned fixture `crates/maos-eval/fixtures/export-v1/` in a preparatory commit, from a Python generator and the existing yank signer, so that nothing in it waits on an unbuilt thing: attestation vectors (one valid, one invalid file per `attestation_*` code, an Index-purpose signature over the same bytes, a trust file naming no matching key), a redaction tree with a canary in every excluded class, one manifest per `export_*` eligibility code plus one eligible `wasm-component` manifest, yank-feed entries (publisher, enrolled vetter, stranger, expired, replay, unmatched, head behind cursor), version-floor pairs and score records. Record the pins: the spine decisions, the E36 signature file and commit, the OCI layout tag read in 40.2. Freeze the tree in `xtask/frozen-fixtures.toml` with an `[[epic_order]]` row.

## Requirements

- **E40-REQ-01a — Content:** The fixture shall hold every group of contract `fixtures.groups` except the cloud group, and the manifest shall list each case id with its expected file.
- **E40-REQ-01b — Independent generation:** The attestation vectors shall be produced by `generate.py` with Python `cryptography`, not by any MAOS code, so the Rust codec and the verifier are tested against an independent writer.
- **E40-REQ-01c — Nothing unbuilt:** The fixture shall contain no cloud response, no runner digest and no E42 timing; the contract's `not_frozen_here` list is the check.
- **E40-REQ-01d — Frozen before code:** `cargo xtask check-fixture-frozen` shall pass with the new row and fail a one-byte edit of any input or expected file.

## Acceptance from the design

- The runner prints every case id of the manifest and the digest of the fixture tree.
- The operator reads the case list once before the freeze (hitl); a different answer to OD-1 to OD-5 changes the set by a new version directory, not an edit.

## Invariants & Boundaries

- Binding invariants: `INV-4`, `INV-8`, `INV-10`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-01a | The frozen tree | Every case id has an expected file | `check-fixture-frozen` plus the manifest runner |
| E40-REQ-01b | Regenerating | Byte-identical output | `generate.py` twice |
| E40-REQ-01d | One byte edited in an input; a case with no expected file | The check fails naming the file | Planted red |
| Planted red | A case in the cloud group | The fixture check fails: nothing unbuilt may be frozen | Planted red |

Verify: Run the manifest runner (every case id and the tree digest print) and `cargo xtask check-fixture-frozen` (pass). Apply the planted edits (a one-byte change, a case with no expected file, a cloud case); each fails; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)

## Notes

- The case list is selected for the recommended answers of OD-1 to OD-5; a different answer is a new version and an explicit regrade. Pins are recorded here and cited by later slices; the E36 signature object is read at `/mnt/build/wt/36.6` (HEAD fb1e669b) and moves to the main tree when E36 merges.
