---
id: 2
type: story
title: "The signature object verifies ML-DSA-44 beside Ed25519 and the dependency passes the gates"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-03]
okrs: [OKR-2]
invariants: [INV-4, INV-5, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-audit/src/signature.rs, crates/maos-audit/src/note.rs, crates/maos-audit/src/trust_file.rs, crates/maos-audit/src/segment.rs, deny.toml, xtask/src/check_export_control.rs, docs/compliance/eccn-classification.md, Cargo.lock]
after: [0]
refined: false
hitl: false
risk: high
---

# The signature object verifies ML-DSA-44 beside Ed25519 and the dependency passes the gates

## Description

Adds ML-DSA-44 verification to the shared signature object in `maos-audit`, using the `ml-dsa` crate pinned `=0.1.3` for verification only, and carries the new dependency through the supply-chain gates. After this story the Rust side verifies type `0x06` lines, reads the trust file v2 and the audit v2 manifest, and signs nothing new.

## Requirements

- **E37-REQ-03a — Algorithm:** The signature object shall name `Algorithm::MlDsa44` beside `Ed25519`, parse the name `ML-DSA-44`, and derive its `key_id` over the raw key.
- **E37-REQ-03b — Verify only:** The `ml-dsa` crate shall be pinned `=0.1.3` in `maos-audit` only, used to verify, and the story shall add no signing call and no key derivation.
- **E37-REQ-03c — Entry:** A signature entry shall carry an ML-DSA-44 signature as 4,840 hex characters, and an entry of another length shall be refused.
- **E37-REQ-03d — Context:** The verifier shall use the empty context that the frozen vectors and torchwood use, and a signature made under another context shall not verify.
- **E37-REQ-03e — Policy:** `SignaturePolicy` shall carry `accept_algorithms` and `required_algorithms`, and a head lacking a required algorithm shall fail the policy check.
- **E37-REQ-03f — Reading v2:** The loaders shall read the trust file v2 and the `maos.audit-segment.v2` manifest, and the Ed25519 paths shall stay byte-identical for v1 files.
- **E37-REQ-03g — Witness lines:** The verifier trait that 37.1 injects shall be implemented for type `0x06` cosignature lines.
- **E37-REQ-03h — Agreement:** NIST ACVP `sigVer` vectors for ML-DSA-44, the 37.0 vectors and a signature made by torchwood shall verify here.
- **E37-REQ-03i — Supply chain:** The story shall update `deny.toml`, the dependency-closure check, the export-control check with the ECCN document, the SBOM inputs and the air-gap shape, and shall record the lockfile diff and the advisories of the pinned version.
- **E37-REQ-03j — Downgrade:** IF a policy requires ML-DSA-44 and a head is Ed25519 only, THEN the check shall refuse it, and a v2 manifest with its ML-DSA entry stripped under the requirement shall be refused.

## Acceptance from the design

- The lockfile diff shall list each new crate and the bump of `ctutils`; the record shall state the advisories open against `ml-dsa` 0.1.3 and say why none reaches a verify-only use. RUSTSEC-2025-0144 is a signing-side timing channel patched in rc.3; GHSA-5x2r-hc65-25f9 and GHSA-h37v-hp6w-2pp8 are verification bugs fixed before 0.1.3 (design section 3, OD-3).
- The story shall not add a feature flag that compiles ML-DSA out except as the existing five feature shapes already require; the air-gap shape keeps verification and has no client.
- The minimum supported Rust version of the pinned crate shall be checked against the workspace toolchain and recorded; it is unconfirmed in the design.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (one honest fallback), `INV-10` (compatibility)
- Must not change: Ed25519 verdicts, the E36 note and manifest bytes, and `DEFAULT_ACCEPT` (`signature.rs:62`, Ed25519 only).
- Must not change: the signing path and the signer file; E37 writes no ML-DSA signature (OD-4b).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E37-REQ-03a, E37-REQ-03c, E37-REQ-03d, E37-REQ-03h | ACVP `sigVer` vectors, the 37.0 vectors, a torchwood signature, a wrong-context signature, a wrong length | Valid ones verify; the rest are refused | `cargo test -p maos-audit` |
| E37-REQ-03e, E37-REQ-03j | A policy requiring ML-DSA-44 with an Ed25519-only head; a v2 manifest with the ML-DSA entry stripped | Both refused | Negative test |
| E37-REQ-03f | The E36 note and manifest tests, then the 37.0 gate | E36 fixture reproduces; gate green | `cargo xtask check-fixture-frozen` |
| E37-REQ-03g | A type `0x06` line from the frozen set | Verifies under the injected trait | Automated test |
| E37-REQ-03i | `cargo deny`, dependency-closure, export-control, the five feature shapes | All pass; record states the lockfile diff and advisories | CI discipline jobs |

Verify: Run the ACVP and torchwood vectors (all verify), run `cargo deny check` and the export-control check (pass), then apply each planted red in turn (a required-ML-DSA policy accepts an Ed25519-only head, a wrong-context signature verifies, a stripped v2 entry is accepted) and see a named test fail.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md, section Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#10-seam-a1-the-algorithm-set
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml (algorithm_set)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-2, Stack)
- tool — https://crates.io/crates/ml-dsa (0.1.3, Apache-2.0 OR MIT, read 2026-12-25)
- advisory — https://rustsec.org/advisories/RUSTSEC-2025-0144.html (opened 2026-12-25)

## Notes

- Decided by the operator, 2026-12-25: OD-2 E (verify now, sign later), OD-3 (`ml-dsa` `=0.1.3`, verification only) and OD-4a (v2 reading in v1.2.0). None holds this story.
- Code anchors (worktree `/mnt/build/wt/36.6`, HEAD 5af52a76): `Algorithm` is `crates/maos-audit/src/signature.rs:41` with one variant, `DEFAULT_ACCEPT` `:62`, `key_id` `:204`, `SignatureEntry` `:390`, `verify_detached` `:497`, `SignaturePolicy` `:573`, `parse_accept` `:590`; the trust file schema is `trust_file.rs:22` (`maos.verifier-trust.v1`) with `UnimplementedKey` `:45` for non-Ed25519 types; the manifest schema is `segment.rs:31` and dual-reads `signature_block` and `signatures` (`:100-143`); `ed25519-dalek` 3 is the only signature crate in `crates/maos-audit/Cargo.toml:19`.
- Risks the plan checkpoint examines: the effect of the `ctutils` bump on other crates, whether `cargo deny` and the air-gap shape accept the new crates, and the crate's own statement that it has not been independently audited (the cross-implementation vectors compensate).
- Open: the FIPS 204 default context being empty is an inference from torchwood's use; the frozen vectors from 37.0 settle it.
