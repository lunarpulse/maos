---
title: "The Host holds one state per witness, never loses the size a witness holds, builds the proof from it and refuses to abandon a witnessed head"
ticket: 3
status: done
---
# 37.3 — build record

## Built

`maos-tlog::witness_state` (the `tlog_witness` table, twelfth of `TABLES`; only `record_cosigned` moves the pointer;
`proof_from` over `since::answer_for`), the retention pin in `prune_checkpoints`, the resume guard with
`maosctl audit resume --abandon-witnessed`, control row `witnessed_tail`.

## Differs from the story

- Proofs are verified with `verify_consistency` in Rust only; the standalone verifier's routine is held to the same
  vectors by the frozen set (`consistency_proof_vectors_across_sizes`), not run over these store-built proofs.
- The expired-block test writes the range record with the expiry code's own encoders, not through an expiry run.
- The proof build time on the E36 harness log is not recorded and no frontier cache is built: that measurement runs
  on the operator's machine with the others (contract `measurement.where_it_runs`).
- An activated Host of an earlier version has no `tlog_witness` until a worker or an import creates it (37.4, 37.5);
  the pin and the guard read its absence as no witness.

## Checks

`maos-tlog` 139/139; the four planted reds of the design (pin removed, table left out of the rebuild, silent resume,
claim stored as cosigned) each fail their named test; `check-failure-modes`.
