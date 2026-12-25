---
id: 0
type: story
title: "An export attestation and its image sidecar are strict signed documents that a verifier with no MAOS code checks"
parent: epic-40-export-and-registry
covers: [E40-REQ-01, R6]
okrs: []
invariants: [INV-4, INV-8, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-registry/src/yank_auth.rs, crates/maos-registry/src/admission.rs, crates/maos-eval/fixtures, xtask/frozen-fixtures.toml, tools/verify-evidence, crates/maos-spirit-cli/src]
after: ['35.1', '36.2C']
refined: false
hitl: true
risk: high
---

# An export attestation and its image sidecar are strict signed documents that a verifier with no MAOS code checks

## Description

The first commit is the fixture `crates/maos-eval/fixtures/export-v1/` from a Python generator and the existing yank signer, so nothing in it waits on an unbuilt thing: an in-image `maos.export.v1` statement and a sidecar `maos.export-image.v1` produced after the layout is closed (no fixed-point cycle), with their signatures; one invalid file per `attestation_*` code; a statement that carries an image digest; an Index-purpose signature over the same bytes; a trust file naming no matching key; a null `release_subject`; a package whose signature does not verify; the eligibility, stop, import and grading groups of contract `fixtures.groups`. Then add the `maos.export.v1` and `maos.export-image.v1` codecs (strict, 64 KiB, unknown fields and duplicate keys refused) to `maos-spirit-cli`, `Purpose::Export` with its own prefixes and an in-process `KeyUse::Export` to the E36 signature object, offline sign and verify under the fixed list `[Ed25519]`, and `tools/verify-export/verify.py` (stdlib plus the `cryptography` wheel the repository carries): both signatures, the sidecar's digest of the in-image statement, every layout digest, the package signature over `package.json` under the carried publisher key, the runner digest and its release vouching, the closed member list and the governance sentence.

## Requirements

- **E40-REQ-01a — Fixture first:** The first commit of this story shall be `crates/maos-eval/fixtures/export-v1/` with a `maos.golden-fixture.v1` manifest, inputs, one expected file per case and a generator, frozen by `cargo xtask check-fixture-frozen`, committed before any code of this slice.
- **E40-REQ-01b — No fixed point:** The in-image statement shall name no image digest; the sidecar, produced after the layout is closed, shall name the image manifest and config digests and the digest of the in-image statement; a statement carrying an image digest shall be refused `attestation_unknown_field`.
- **E40-REQ-01c — Purposes:** Each statement shall carry a detached `Export` signature under its own prefix, accepted algorithms `[Ed25519]`; an Index-purpose or SkillManifest-purpose signature over the same bytes shall fail `attestation_purpose_mismatch`.
- **E40-REQ-01d — Publisher provenance:** `verify.py` shall verify the original package signature over `package.json` under the carried publisher key and shall compare the manifest, artifact and compliance-envelope digests with the statement.
- **E40-REQ-01e — Runner vouching:** `verify.py` shall refuse a null `release_subject` and a runner digest that neither release evidence nor the importer's `runners` pin names (`attestation_runner_unvouched`).
- **E40-REQ-01f — Closed layout:** The verifier shall recompute every blob, index and config digest and refuse any member outside the fixed list and a missing governance sentence.

## Verification

The runner prints every case id and the tree digest; `cargo xtask check-fixture-frozen` passes; the Rust vectors and `verify.py` reproduce every vector. Planted reds, each failing a named case: verify under any `KeyUse`; compare only the layout's index digest and not every blob; skip the package signature; accept a null `release_subject`; accept an in-image statement that names an image digest; accept an Index-purpose signature. A one-byte edit of the fixture, a case with no expected file and a fixture committed after the first code commit each fail the freeze; revert.

## Invariants & Boundaries

- Binding invariants: `INV-4`, `INV-8`, `INV-10`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, the registry's package signature (D3), E36's frozen bytes.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#5-seam-s1-the-attestation-the-signature-and-the-verifier
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (export.attestation, fixtures)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-2, AD-7)

## Notes

- Merges v1.0.0's 40.0 and 40.1 (review slice list). The E36 signature object is read at `/mnt/build/wt/36.6` (HEAD fb1e669b) until 36.2C lands in the main tree. Open: OD-1, OD-2, OD-3, OD-5 select cases; the list is for the recommended answers; a different answer is a new version and a regrade. The stop group freezes `expired authorization -> acts` (crates/maos-registry/src/yank_auth.rs:1-2, :158-180).
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
