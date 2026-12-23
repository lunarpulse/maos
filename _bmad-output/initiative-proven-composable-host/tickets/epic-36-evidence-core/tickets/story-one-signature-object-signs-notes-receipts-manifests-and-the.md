---
id: '2C'
type: story
title: "One signature object signs notes, receipts, manifests and the index"
parent: epic-36-evidence-core
covers: [E36-REQ-08, E36-REQ-62, E36-REQ-63, E36-REQ-70, E36-REQ-111, E36-REQ-162]
invariants: [INV-4, INV-5, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, crates/maos-audit/src/segment.rs]
after: [0, '35.1']
refined: true
hitl: false
risk: medium
---

# One signature object signs notes, receipts, manifests and the index

## Description

Lands the one signature-list type that notes, receipts, manifests and the bundle index share, the derived evidence key, the Rust verifier algorithm checks and the `verify-segments` no-key exit. Manifests are dual-written, so an old reader still verifies them.

## Requirements

- **E36-REQ-08 — Signature list:** The Host shall sign each checkpoint with Ed25519, the signature type of the pinned audit key, in the signature list type of spine AD-2.
- **E36-REQ-62 — Rust verifiers check the algorithm:** IF a signature block names an algorithm outside the accepted list, THEN `maosctl audit verify-bundle` and `verify-segments` shall refuse the artifact.
- **E36-REQ-63 — No key, no pass (OD-5):** IF `maosctl audit verify-segments` has no key to check signatures, THEN it shall exit non-zero and state that signatures were not checked.
- **E36-REQ-70 — Host applies the policy:** The Host shall apply the accepted algorithms and the required valid-signature count from additive host keys whenever it verifies a checkpoint.
- **E36-REQ-111 — Evidence key:** The Host shall sign notes, receipts and the bundle index with a derived evidence key distinct from the key that signs manifests and bundles.
- **E36-REQ-162 — Rust loader limits:** The Rust key loader shall reject a key whose y is not below p.

## Acceptance from the design

- A dual-written manifest shall verify under an old reader.
- A manifest with its `signatures` stripped shall never raise a signature count, and an empty `signatures` list shall fail as `format`.
- The `maosctl audit verify-segments` slice shall stay held until the operator rules on OD-5.
- The Rust trust-file loader shall reject a public key with y not below p, so Python and dalek verdicts cannot differ on the vector set.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (fail closed), `INV-10` (compatibility)
- Must not change: Issued evidence: the manifest's signed digest stays byte-identical to schema v1, so every artifact issued before this story still verifies (INV-10).
- Must not change: Audit bundles and trajectory bundles: unchanged in this epic (contract `signature_list.audit_bundle_and_trajectory`).
- Must not change: Files: this story touches different files from 36.2-A and 36.2-B and can run beside them.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-08 | A checkpoint note signed by the Host | One Ed25519 line in the AD-2 signature list, with the key id derived as the contract says | Unit test of the signature-list type |
| E36-REQ-111 | Derive the evidence key from the audit seed | Notes, receipts and the index verify under the evidence key and never under the manifest key; manifests verify under the base key | Key-use unit test |
| E36-REQ-62 | A signature block naming an algorithm outside the accepted list | `maosctl audit verify-bundle` and `verify-segments` refuse the artifact | Negative test per command |
| E36-REQ-63 | `maosctl audit verify-segments` with no key | Behaviour follows the recorded OD-5 ruling (recommendation: non-zero exit and a statement that signatures were not checked) | CLI test; held until OD-5 is ruled |
| E36-REQ-70 | Set `audit_accept_algorithms` and `audit_required_signatures`; leave them absent | The Host applies the keys when it verifies a checkpoint; absent keys follow the recorded OD-6 ruling (recommendation: Ed25519 and one signature) | Host-configuration test |
| E36-REQ-162 | A public key whose y is not below p | The Rust loader rejects it, as the Python verifier does | Shared vector file in the Rust test |

Verify: Dual-write a manifest, verify it with a reader built before this story and with the new reader, then strip its `signatures` and see the count not rise; run `maosctl audit verify-segments` on a segment set with no audit key and see a non-zero exit that says signatures were not checked.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-3--the-note-the-evidence-subkey-key-ids-the-trust-file-and-the-policy-ad-27 (C-3, AD-27)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#ad-27--evidence-subkey-name-free-key-ids-purposes-and-bounds-dual-written-manifests (AD-27)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (evidence_subkey, signature_list, verifier_trust_file)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.2-C.
- Waiting: the design holds only the `verify-segments` slice for OD-5, and E36-REQ-70 follows OD-6's recommended default. The entry carries both questions as one unknown so it does not show as ready; if the operator wants the rest of the story to start first, split the slice (E36-REQ-63) into its own entry.
- Assumption: OD-5 option A (exit non-zero) and OD-6 option A (Ed25519, one signature) are John's recommendations, written into E36-REQ-63 and E36-REQ-70 as the default; a different ruling changes those clauses, not the story's structure.
- Unknown: The operator has not ruled on OD-5, `maosctl audit verify-segments` with no key to check signatures (exit non-zero, exit zero with a warning, or an explicit unchecked flag); OD-6, the Host signature policy when the operator sets none (Ed25519 with one valid signature, or refuse to verify until a policy is set); the story is held until each ruling is recorded as a dated Decision.
