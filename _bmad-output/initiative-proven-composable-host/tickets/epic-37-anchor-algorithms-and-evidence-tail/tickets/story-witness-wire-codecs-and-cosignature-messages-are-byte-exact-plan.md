---
title: "Witness wire codecs and cosignature messages are byte-exact for both signature types"
ticket: 1
status: done
---
# 37.1 — build record

`crates/maos-tlog/src/witness.rs` (request body, answers, both cosigned messages, key hints, signature lines,
`SignatureVerifier` injected) and `tests/witness_vectors.rs` against `evidence-anchor-v1`.

Differs from the story: the tests verify Ed25519 with `ed25519-dalek` (a dev-dependency) and, for ML-DSA-44, pass
only the exact (key, message, signature) triples of the capture that torchwood verified, until 37.2 brings the
library. The planted reds (time and origin swapped, two-byte name length, no type byte in the hint) each fail two
tests.

The codec refuses a whole 200 body when one line is outside the grammar; the frozen set does not say what a mixed
answer does.
