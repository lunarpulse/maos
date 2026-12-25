---
id: 1
type: story
title: "Witness wire codecs and cosignature messages are byte-exact for both signature types"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-02]
okrs: [OKR-2]
invariants: [INV-4, INV-10]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-tlog/src/note.rs, crates/maos-tlog/src/proof.rs, crates/maos-tlog/src/signer.rs, crates/maos-audit/src/note.rs]
after: [0]
refined: false
hitl: false
risk: medium
---

# Witness wire codecs and cosignature messages are byte-exact for both signature types

## Description

Adds the pure `witness` module to `maos-tlog`: the `add-checkpoint` request body, the parsed answers, the `cosignature/v1` and `CosignedSubtree` messages, the type `0x04` and `0x06` key hints and the cosignature note lines. It signs and verifies nothing and opens no socket, so every later story builds on bytes that already equal the frozen vectors.

## Requirements

- **E37-REQ-02a — Request body:** WHEN the Host builds an `add-checkpoint` body, the codec shall emit the old size line, the proof lines and a blank line before the note, equal to the frozen vector byte for byte.
- **E37-REQ-02b — Ed25519 message:** The codec shall build the `cosignature/v1` message as the header, the decimal `time` line and the checkpoint body, equal to the frozen vector.
- **E37-REQ-02c — ML-DSA-44 message:** The codec shall build the `CosignedSubtree` message with a one-byte cosigner-name length and a start of 0, equal to the frozen vector.
- **E37-REQ-02d — Key hints:** The codec shall derive the type `0x04` and `0x06` key hints from the name, a newline, the type byte and the raw key, equal to the frozen vectors.
- **E37-REQ-02e — Note lines:** The codec shall encode and parse a cosignature line whose payload is the 4-byte hint, the 8-byte time and the signature, with the length checked per type.
- **E37-REQ-02f — Answers:** The codec shall parse a 200, a 409 with its size line, and each error answer into a named result, keeping two 409 answers in a row as two.
- **E37-REQ-02g — Hostile input:** IF a proof has more than 63 lines, a base64 line is not canonical, a size has a leading zero, a payload has the wrong length for its type, a name holds a plus or a space, or an answer exceeds 64 KiB, THEN the codec shall refuse it with a named error.
- **E37-REQ-02h — Pure:** The module shall depend on `sha2` and `base64` only, take verification as an injected trait, open no socket and leave `assemble_note` and every E36 byte unchanged.

## Acceptance from the design

- The module shall follow tlog-witness v1.1.0 and tlog-cosignature v1.1.0 as read on 2026-12-25; the frozen vectors of 37.0 are the authority where the pages are silent.
- A 409 answer shall carry its size as the witness's claim only; the codec shall return it unverified and name it so.
- The injected verifier trait shall be implemented in `maos-audit` by 37.2; here the tests use a stub that is checked against torchwood's lines in the fixture.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-10` (compatibility)
- Must not change: the note bytes of every E36 head; `crates/maos-tlog/src/note.rs` (`assemble_note`) and the E36 fixture verdicts.
- Must not change: the pure-crate rule of E36 (`tree_store.pure_crate`): no new dependency.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E37-REQ-02a, E37-REQ-02b, E37-REQ-02c, E37-REQ-02d, E37-REQ-02e | Every wire vector of the frozen set | Output equals the vector byte for byte | `cargo test -p maos-tlog` against `evidence-anchor-v1` |
| E37-REQ-02f | A 200, a 409, each error answer, two 409 answers in a row | Named results; two 409 kept as two | Automated test |
| E37-REQ-02g | A 64-line proof, non-canonical base64, `007` size, wrong payload length, `a+b` name, 65 KiB answer | Each refused with its named error | Negative test |
| E37-REQ-02h | Run the E36 note tests and the 37.0 gate | E36 fixture notes reproduce; gate green | `cargo xtask check-fixture-frozen` |
| Planted reds | Swap the `time` and origin lines of the Ed25519 message; give the cosigner name a two-byte length; derive the hint without the type byte | Each fails a named vector | Planted red |

Verify: Run the `maos-tlog` witness tests (every vector passes), apply each of the three planted edits in turn (each fails a named vector), revert, and run `cargo xtask check-fixture-frozen` (passes).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md, section Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#4-seam-w1-the-witness-protocol
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml (witness_protocol, cosignature_formats)
- spec — https://c2sp.org/tlog-witness@v1.1.0 (read 2026-12-25)
- spec — https://c2sp.org/tlog-cosignature@v1.1.0 (read 2026-12-25)
- spec — https://c2sp.org/signed-note@v1.1.0 (read 2026-12-25)

## Notes

- Code anchors (worktree `/mnt/build/wt/36.6`, HEAD 5af52a76): `crates/maos-tlog/src/lib.rs` declares the modules (the new `witness` module joins `note` at the list around `:50`); `Algorithm` and `key_id` are `crates/maos-audit/src/signature.rs:41` and `:204`; `verify_consistency` is `crates/maos-tlog/src/proof.rs:185`.
- The module name `witness` is a design choice (contract `witness_protocol`); the plan may place it beside `note.rs` as a sibling file.
- Decided by the operator, 2026-12-25: OD-2 E means type `0x06` lines are parsed and verified here and in 37.2, and none are written by the Host (37.11 is deferred).
