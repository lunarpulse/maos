---
title: 'pch/36.2-C One signature object signs notes, receipts, manifests and the index'
type: feature
ticket: 2C
created: '2026-12-25'
status: built
baseline_revision: '98d677e78b3ea82415253cc1e1be72d880cea97b'
route: full
route_source: pinned
risk: medium
review: full
review_source: pinned
lenses_ran: [adversarial, contract, compatibility]
review_loop_iteration: 3
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - crates/maos-audit/src/segment.rs
---

## Intent

**Traces:** E36-REQ-08, -62, -63, -70, -111, -162; INV-4, INV-5, INV-10; AD-27, C-3. Story: [story-one-signature-object-signs-notes-receipts-manifests-and-the.md](story-one-signature-object-signs-notes-receipts-manifests-and-the.md). Operator rulings: OD-5 A (no key, no pass), OD-6 A (Ed25519 and one valid signature).

**Problem:** Notes, receipts, manifests and the index had no shared signature object; the manifest key signed everything; the Rust verifiers never looked at the algorithm; `verify-segments` passed with no key.

**Approach:** One `SignatureList` purpose-bound by key use and domain prefix; an evidence subkey (HKDF-SHA-256, info `maos.evidence.v1`); dual-written manifests over the unchanged schema v1 digest; a strict Rust trust-file loader and producer; algorithm refusal and the no-key exit in the verbs; the two Host keys as additive settings.

## Code Map

- `crates/maos-audit/src/signature.rs` (new) -- `SignatureList`, `SignatureEntry`, `Purpose`, `KeyUse`, `PinnedKey`, `verify_detached`, strict Ed25519 rule, `SignaturePolicy`.
- `crates/maos-audit/src/evidence_key.rs` (new) -- `EvidenceKey`: derivation, `sign` (never a manifest), `sign_raw`, `id4`.
- `crates/maos-audit/src/note.rs` (new) -- strict note grammar, producer, `valid_signers`, `verify_head` and `VerifiedHead` (the one head entry point).
- `crates/maos-audit/src/trust_file.rs` (new) -- strict loader and producer, 64 MiB limit, unsupported pins kept.
- `crates/maos-audit/src/segment.rs`, `sealed_export.rs` -- `signatures` field, dual write, `_accepting` variants, declared-algorithm gate, `verify_bundle_accepting`.
- `crates/maos-cli/src/{cli,subcommands}.rs` -- `--trust` on both verbs (alone it supplies the keys), no-key exit 2, `trust-file`.
- `crates/maos-bin/src/{host_config,env_contract,main}.rs` -- `audit_accept_algorithms`, `audit_required_signatures`, policy kept in `HostConfig`, boot refusals.
- `docs/maos.dev/run-maos.md`, `docs/adr/ADR-072-audit-store-rotation.md`.
- Tests: `maos-audit/tests/{signature_list,checkpoint_note,trust_file,manifest_dual_write}_36_2c.rs`, `maos-cli/tests/signatures_36_2c.rs`, `maos-bin/tests/audit_policy_36_2c.rs`; `segment_verify_22_6.rs` and `ed25519_vectors_36_0.rs` updated.

## Tasks & Acceptance

- [x] Signature list, evidence key, note, trust file -- REQ-08, -111, -162
- [x] Dual-written manifests, old reader still verifies -- INV-10
- [x] Algorithm refusal in both verbs; `verify-segments` no key exits 2 -- REQ-62, -63
- [x] Host keys, boot refusals, policy in Host state -- REQ-70
- [x] Docs and callers (none relied on the old exit 0 outside the one test, ADR-072 and the run guide)

## Implementation Notes

- **No key exits 2**, not 1: 1 stays "broken or a signature refused". The chain is still checked; broken chains exit 1.
- **Empty `signatures`** is "no valid signature" and never falls back to the block (contract v1.4.1/1.4.2); the story text said `format` and is stale.
- **Stripping** holds for dual-written manifests: removing the list leaves the legacy block (the same one signature), removing both leaves none. A block-only document is what a legacy manifest looks like.
- **Boot refuses a threshold above one**: this Host signs with one checkpoint key. The verifier-side policy and trust file still take 1 to 16.
- **Known differences from the Python verifier (for the contract):** Rust `verify-bundle` and `verify-segments` refuse an artifact whose signature entry or block names an algorithm outside the accepted list (E36-REQ-62) even when another entry is valid; the Python verifier takes the algorithm from the pinned key and accepts it.
- **Not built here (36.2-D):** the production caller of `verify_head`, the signer installation, retired keys and bounds in `trust-file` (they need the signer state), refusing `--seed` keys that predate a rotation.
- **Declined:** purpose-typed signing (finding R3-10) would add types and remove no code or accessor. Class label only: a 40-digit integer in a trust file is `input_unreadable` here, `input_limit` in Python.

## Plan Change Log

- Round 2: trust-file limit 16 MiB to 64 MiB (contract v1.4.2).
- Round 3: `verify_head` takes the loaded trust file and returns `VerifiedHead`; `--trust` alone is a key source; boot refuses a threshold above one.

## Review Triage Log

Round 1 (ReviewSignatures): 14 findings, P1 7, P2 7; 14 fixed, 0 rejected. Policy applied and retained, `--trust` pins honoured, region from the sealer's resolver, seed never overwritten, null list, attester binding, empty-override presence; declared-algorithm gate, objects only, null constraints, unsupported pins kept, immutable note, one head verifier, no-key line.

Round 2 (ReviewSignatures): 6 findings (P1 1 compile, P2 3, coverage 1, partial 1); 6 fixed. E0282, raw-key dedup before type dispatch, one 64 MiB limit at `load` and `parse`, object-only entries, isolated HOME in CLI tests, the algorithm-only verify-bundle test.

Round 3 (FableSignatures, verdict merge): 12 findings, P1 0, P2 5, P3 7; 10 fixed, 1 recorded, 1 declined.

| # | Finding | Route | Evidence |
|---|---------|-------|----------|
| 1 | head policy dropped unsupported pins | fixed | `a_pinned_key_of_an_unsupported_type_notes_policy_algorithm` |
| 2 | `--trust` refused beside a single-file bundle | fixed | `a_trust_file_beside_a_single_file_bundle_is_accepted` |
| 3 | boot accepted an unmeetable count | fixed | `a_threshold_above_the_hosts_checkpoint_keys_refuses_the_boot`, binary test |
| 4 | `verify_head` entry unreachable from `maosctl` | fixed | `maos_audit::note::verify_head` is the entry; run guide says `maosctl` reads its environment |
| 5 | receipts and index could not use the object | fixed | `verify_detached` test over the fixture's receipts and index |
| 6 | one bad entry killed a manifest | fixed | `a_malformed_list_entry_is_skipped_and_never_verifies` |
| 7 | arrays accepted for manifest and block | fixed | `a_manifest_or_block_written_as_an_array_is_refused` |
| 8 | Rust refuses algorithm names Python accepts | recorded | sentence in Implementation Notes for the contract |
| 9 | grammar stricter than the contract | fixed | control-character and foreign-origin tests |
| 10 | key use one-sided in types | declined | adds types, removes no code |
| 11 | sign and verify outputs short for D | fixed | `sign_raw`, `id4`, `VerifiedHead`, `covers_leaf_index` tests |
| 12 | `--trust` alone, rotation | fixed (first bullet) | `trust_alone_uses_every_eligible_manifest_pin`; rest is 36.2-D |

## Verification

**Commands** (`env -u CI -u GITHUB_ACTIONS cargo --locked ...`, `CARGO_TARGET_DIR=/mnt/build/wt-target/36.2C`):
- `test -p maos-audit --test checkpoint_note_36_2c --test ed25519_vectors_36_0 --test manifest_dual_write_36_2c --test signature_list_36_2c --test trust_file_36_2c` -- 13, 1, 16, 19, 18 passed
- `test -p maos-audit --lib` -- 160 passed
- `test -p maos-cli --test segment_verify_22_6 --test signatures_36_2c` -- 4, 18 passed; `--lib` 65 passed
- `test -p maos-bin --test audit_policy_36_2c --test audit_rotation_22_6 --test host_config_22_1` -- 10, 15, 26 passed; `--lib host_config` 5 passed
- `fmt -- --check` exit 0; `clippy -p maos-audit` clean for the new code; `xtask check-env-contract` (224 vars), `check-failure-modes`, `check-fixture-frozen`, `check-host-surface`, `check-dependency-closure` exit 0

**Planted reds** (each rule broken, the named test failed, file restored): y below p; small-order key; HKDF info; null list; attester binding; empty list fallback; declared algorithm gate; raw-key dedup; document limit; object-only entry; empty override; origin before signatures; note origin grammar; no key passes; output overwrite; pin ignored; region ignored; no-key line on a broken chain; Host policy ignored; empty env lowers; unsupported pins; trust dir for a bundle file; threshold above keys (twice); lenient list; objects only; control characters; leaf index; `--trust` alone. One control was dead code and was removed instead (entry algorithm equal to the pin's: one algorithm makes it unreachable).

## Auto Run Result

Built. Compiled first pass; three review rounds closed as above; no open P1 or P2. Pre-existing clippy error in `maos-cli` lib tests (`from_mode(0)` at `subcommands.rs`) is outside this story. Left for 36.2-D: the production caller of `verify_head`, signer installation, retired keys in `trust-file`.
