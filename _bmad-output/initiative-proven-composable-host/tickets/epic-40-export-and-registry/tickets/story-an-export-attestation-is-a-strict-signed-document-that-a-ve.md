---
id: 1
type: story
title: "An export attestation is a strict signed document that a verifier with no MAOS code checks"
parent: epic-40-export-and-registry
covers: [E40-REQ-02]
okrs: ["OKR-3"]
invariants: ["INV-4", "INV-10"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, 36.6:crates/maos-audit/src/signature.rs, tools/verify-evidence]
after: [0]
refined: false
hitl: false
risk: high
---

# An export attestation is a strict signed document that a verifier with no MAOS code checks

## Description

Add the `maos.export.v1` codec (strict, 64 KiB, unknown fields and duplicate keys refused) to `maos-spirit-cli`, `Purpose::Export` with its own prefix and an in-process `KeyUse::Export` to the E36 signature object, offline sign and verify under the fixed list `[Ed25519]`, and `tools/verify-export/verify.py` (stdlib plus the `cryptography` wheel already in the repository root) that checks an attestation, recomputes every layout digest and refuses a member outside the fixed list.

## Requirements

- **E40-REQ-02a — Document:** The codec shall refuse unknown fields, duplicate keys and any value outside the contract's `export.attestation.fields`, with one named code each.
- **E40-REQ-02b — Purpose:** A signature made for any other purpose (`Index`, `Manifest`, `SkillManifest`, `Note`, `Receipt`) shall never verify as an export, and an export signature shall never verify as one of them.
- **E40-REQ-02c — Fixed list:** The attestation shall be accepted under `[Ed25519]`, not `audit_accept_algorithms`.
- **E40-REQ-02d — Second implementation:** The verifier shall share no code with the Rust codec and shall reproduce every vector of 40.0.
- **E40-REQ-02e — No change to E36:** `KeyUse::parse` shall not return `Export`; `tools/verify-evidence/verify.py` and the E36 trust file shall be byte-identical.

## Acceptance from the design

- The governance sentence is checked verbatim by the verifier; its absence is `attestation_governance_statement_missing`.

## Invariants & Boundaries

- Binding invariants: `INV-4`, `INV-10`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-02a | Each invalid fixture file | Its named code | Rust test and `verify.py` |
| E40-REQ-02b | An Index-purpose signature over the same bytes | `attestation_purpose_mismatch` | Both implementations |
| E40-REQ-02e | `git diff` of verify-evidence and the trust schema | Empty | Path check |
| Planted red | Verify the signature under any `KeyUse`; compare only the layout index digest | The purpose case and a swapped-blob case pass and the test fails | Planted red |

Verify: Run the Rust vectors and `verify.py` over the frozen fixture (every vector reproduces). Apply the planted edits (any key use accepted; blob digests not recomputed); the purpose and swapped-blob cases fail; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#5-seam-s1-the-attestation-the-signature-and-the-verifier
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (export.attestation, export.verifier)

## Notes

- The signature object is in the worktree at fb1e669b, not the main tree; this slice merges after E36's. Merge order with 37.2 and 41.1 (all edit `signature.rs`): 37.2, 41.1, then this. The OCI layout bytes the verifier recomputes are those of 40.0's synthetic layout until 40.2 builds a real one.
