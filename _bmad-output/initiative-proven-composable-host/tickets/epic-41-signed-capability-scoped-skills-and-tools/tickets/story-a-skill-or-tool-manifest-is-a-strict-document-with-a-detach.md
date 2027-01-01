---
id: 1
type: story
title: "A skill or tool manifest is a strict document with a detached signature that verifies under no other purpose, against keys pinned for its kind and id"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-02]
okrs: [OKR-4]
invariants: [INV-4, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-audit/src/signature.rs, crates/maos-skill/src/schema.rs, crates/maos-domain/src/publisher_trust.rs, crates/maos-bin/src/publisher_trust.rs, crates/maos-cli/src/subcommands.rs, docs/errors/error-catalog.json]
after: [0, "37.2"]
refined: false
hitl: false
risk: high
---

# A skill or tool manifest is a strict document with a detached signature that verifies under no other purpose, against keys pinned for its kind and id

## Description

The pure core of the epic: the `maos.skill-manifest.v1` codec, the new signature purpose, the pin kinds and the offline commands. It admits nothing and writes no ledger. Every later slice builds on bytes that already equal the frozen vectors.

## Requirements

- **E41-REQ-02a — Strict document:** The codec shall read one JSON object of at most 64 KiB and refuse an unknown field, a duplicate key, a path with `..`, a file list over 32 entries or 1 MiB, more than 32 capabilities, a capability kind outside the four of contract `capability_grammar` (`mcp.call`, `log.recall`, `log.fetch`, `skill.author.self`) and a schema keyword outside the subset, each with its named code.
- **E41-REQ-02b — Purpose:** `Purpose::SkillManifest` shall sign `maos.skill-manifest.v1` LF followed by the SHA-256 of the file as shipped, and no signature made for another purpose shall verify under it or the converse.
- **E41-REQ-02c — Pinned keys:** The verifier shall build one `PinnedKey` per key the pins file lists for the manifest's kind and id, match the entry's `key_id`, apply the fixed list `[Ed25519]` and need one valid entry; no entry is `publisher_unanchored` and a key outside the entry is `publisher_mismatch`.
- **E41-REQ-02d — Kind inside the bytes:** A manifest signed as `tool_server` shall not verify as `skill`, even under a key pinned for both names.
- **E41-REQ-02e — Pin kinds:** The pins file shall accept kinds `skill` and `tool` at version 1, and an unknown kind shall stay `publisher_pins_invalid`.
- **E41-REQ-02f — Offline commands:** `maosctl skills keygen` (which records the key id in `skill-local-keys.json`), `sign` and `verify` shall open no socket, exist in every build and run the same verification function as boot.
- **E41-REQ-02g — Trust file untouched:** `KeyUse::Skill` shall not be returned by `KeyUse::parse`; E36's trust file and `verify.py` shall still refuse the word.
- **E41-REQ-02h — No other signer or algorithm:** `EvidenceKey::sign_raw` and `EvidenceKey::sign` shall refuse `KeyUse::Skill`, and an ML-DSA entry shall never verify for it.

## Acceptance from the design

- The signed message is built from the shipped bytes; the codec re-serialises nothing.
- The evidence key never signs a skill manifest. Both of its signing functions refuse `KeyUse::Manifest` and nothing else today (`crates/maos-audit/src/evidence_key.rs:92`, `:110`), so a new `KeyUse::Skill` would pass until this story refuses it.
- 37.2 is done: `signature.rs` verifies ML-DSA-44 and matches on `KeyUse` for its context (`:536-539`). This story uses a fixed `[Ed25519]` list and reads no 37.2 policy, so an audit policy of ML-DSA only does not refuse a manifest.

## Invariants & Boundaries

- Binding invariants: `INV-4`, `INV-10`
- Must not change: the bytes or verdicts of E36's notes, manifests and receipts, or the E36 and E37 fixtures.
- Must not change: `maos-kernel-core` (forecast 0).
- No new dependency (`ed25519-dalek` 3.0.0 through `maos-audit`, `sha2`, `semver`).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-02a | Each invalid manifest of the frozen set | Its named code | `cargo test -p maos-skill` against `skill-admission-v1` |
| E41-REQ-02b | Signatures made for Manifest, Index, Note and Receipt, and a skill signature checked as each | Every cross-check fails | Vector test, second implementation |
| E41-REQ-02c, E41-REQ-02d | A key in another entry; a tool manifest under a key pinned for both | `publisher_mismatch`; `manifest_invalid` for the kind | Automated test |
| E41-REQ-02e | A pins file with `skill` and `tool`; one with `agent` | Parses; `publisher_pins_invalid` | Automated test |
| E41-REQ-02f | `keygen`, `sign`, `verify` in a sandbox with no network | Verifies; opens no socket | Test that fails on a socket |
| E41-REQ-02g | A trust file with use `skill` | `verify.py` and the Rust reader refuse it | E36 tests |
| E41-REQ-02h | Signing a skill purpose with the evidence key through each function; an ML-DSA entry | Refused | Automated test |
| Planted reds | Sign with the segment-manifest prefix; verify against the keys of every entry; keep the last of a duplicate key; accept zero required signatures | Each fails a named vector | Planted red |

Verify: Run the vector tests in `maos-skill` and `maos-audit` (all pass), apply each of the four planted edits in turn (each fails a named vector), revert, and run the E36 note tests and `cargo xtask check-fixture-frozen` (pass).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/epic-41-signed-capability-scoped-skills-and-tools.md, section Boundaries
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#5-seam-s1-the-manifest-document-and-its-signature
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (manifest, capability_grammar, signature)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (publisher_trust)

## Notes

- Code anchors: `Purpose` and `KeyUse` at `crates/maos-audit/src/signature.rs:94-194`; the index purpose, the shipped-bytes precedent, at `:178-183`; `SignatureList::verify_one` at `:645-670`; `PinKind` at `crates/maos-domain/src/publisher_trust.rs:8-21`; the pins parser at `crates/maos-bin/src/publisher_trust.rs:146-198`; the skill id charset and semver rule at `crates/maos-skill/src/schema.rs:175-191`.
- Decided by the operator, 2026-12-25: OD-1 C holds the local-keys record here and the two-figure report in 41.6. The ambient-authority frontmatter check moved to 41.7 and the `revocation` document kind is dropped (OD-6 C).
- No new `Scope` variant and no `iac.send` or `tool.call` kind: both are refused `capability_not_enforceable`.
