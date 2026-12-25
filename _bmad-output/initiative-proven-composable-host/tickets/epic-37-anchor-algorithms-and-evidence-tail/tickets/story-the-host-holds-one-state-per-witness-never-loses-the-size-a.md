---
id: 3
type: story
title: "The Host holds one state per witness, never loses the size a witness holds, builds the proof from it and refuses to abandon a witnessed head"
parent: epic-37-anchor-algorithms-and-evidence-tail
covers: [E37-REQ-04]
okrs: [OKR-2]
invariants: [INV-4, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml, crates/maos-tlog/src/since.rs, crates/maos-tlog/src/store.rs, crates/maos-tlog/src/expiry.rs, crates/maos-tlog/src/prune.rs, crates/maos-tlog/src/schema.rs, crates/maos-tlog/src/resume.rs, crates/maos-iac/src/adapter/transparency_log/checkpoint.rs, docs/controls/failure-modes.toml]
after: [1, '36.4']
refined: false
hitl: false
risk: high
---

# The Host holds one state per witness, never loses the size a witness holds, builds the proof from it and refuses to abandon a witnessed head

## Description

Gives the Host the local memory a witness lane needs: a `tlog_witness` row per witness, the retention that keeps every size a witness holds provable, the consistency proof built from that size through the existing expiry-aware reader, and a resume guard that stops an operator from silently abandoning a head an outside witness has already signed. No network code is added here; 37.4 and 37.5 use these rows.

## Requirements

- **E37-REQ-04a — Table:** The Host shall add the table `tlog_witness`, one row per witness, with `cosigned_size`, `cosigned_root`, `sent_size`, `claimed_size`, the state and its key list, as the twelfth name of `TABLES`.
- **E37-REQ-04b — Verified pointer:** The Host shall set `cosigned_size` and `cosigned_root` only from a verified 200, and shall never set them from a 409 size or an imported unverified answer.
- **E37-REQ-04c — Claim apart:** The Host shall keep a size a witness merely claims in `claimed_size`, and a claim shall move no pointer.
- **E37-REQ-04d — One row:** A witness with two keys shall have one row and one pointer.
- **E37-REQ-04e — Proof source:** WHEN the Host needs a proof from a witness's old size, it shall call `since::answer_for`, verify the proof locally with `verify_consistency` before use, and map `Abandoned` to `conflict` and `UnknownOrPruned` to `witness_size_unprovable`.
- **E37-REQ-04f — Retention pin:** The checkpoint prune shall keep the checkpoint rows at `cosigned_size` and `sent_size` of every witness, and expiry shall keep the tiles that make those sizes provable.
- **E37-REQ-04g — Byte charge:** The Host shall charge every added table row and appended note line to the rotation counter, and `store_bytes` shall equal the recount `counted_used_bytes` after a million appended note bytes.
- **E37-REQ-04h — Resume guard:** IF `maosctl audit resume` would abandon a head that a verified `cosigned_size` lies above, THEN it shall exit non-zero and change nothing unless `--abandon-witnessed` names it, and with the flag it shall succeed and print what it costs.
- **E37-REQ-04i — Control row:** The story shall add the control row `witnessed_tail` to `docs/controls/failure-modes.toml` with one planted red per mechanism.

## Acceptance from the design

- The proof for an old size shall verify with `verify_consistency` in Rust and with the standalone verifier's own routine on the same inputs, at sizes at the start, the middle and the end of a block, at 3 inside an expired 1,024-leaf block, and across two expiry generations.
- An abandoned or unknown size shall return its named state and no panic.
- The proof build time shall be recorded on the largest log the E36 harness prefill builds, with its size; above 1 s the story shall cache the old frontier in `tlog_witness` before it closes.
- The planted reds are: delete the pin (the old-size-after-prune case fails), leave the new table out of `TABLES` (the byte recount fails), let `resume` abandon a witnessed head silently (the resume test fails), store a 409 size in `cosigned_size` (the claim-versus-verified test fails).

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (one honest fallback), `INV-6` (bounded cost)
- Must not change: E36's seven-day and one-per-UTC-day checkpoint rule for rows no witness pins; the E36 rotation, scrub and expiry results for a Host with no witness row.
- Must not change: the order and meaning of the existing eleven `TABLES` names and the frozen index rules.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E37-REQ-04e | Old sizes at block start, middle and end; size 3 in an expired block; two expiry generations | The proof verifies in Rust and in the verifier's routine | `cargo test -p maos-tlog` |
| E37-REQ-04e | An abandoned size; an unknown size | `conflict`; `witness_size_unprovable` | Automated test |
| E37-REQ-04f | A pinned checkpoint older than seven days; an expiry run | The checkpoint row and its tiles survive | Automated test |
| E37-REQ-04a, E37-REQ-04g | A million appended note bytes; the new table added to `TABLES` | `store_bytes` equals the `counted_used_bytes` recount | Automated test |
| E37-REQ-04b, E37-REQ-04c, E37-REQ-04d | A 409 size; a dual-key witness | `claimed_size` set, no pointer moved; one row | Automated test |
| E37-REQ-04h | `resume` below a verified cosigned size without and with `--abandon-witnessed` | Non-zero and unchanged; success naming the cost | CLI test |
| E37-REQ-04i | Each planted red | Each fails its named test | Planted red |

Verify: Run the witness-state tests (all pass), apply each of the four planted reds from the design in turn (each fails the named test), and run `maosctl audit resume` below a verified cosigned size on a scratch Host, first without the flag (exits non-zero, database unchanged) and then with it.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/epic-37-anchor-algorithms-and-evidence-tail.md, section Notes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#5-seam-w2-the-consistency-proof-a-witness-needs
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#9-seam-w6-the-truncated-tail
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml (storage, truncated_tail.resume_guard, controls)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (tree_store, retention, signer_state)

## Notes

- Code anchors (worktree `/mnt/build/wt/36.6`, HEAD 5af52a76): `TABLES: [&str; 11]` is `crates/maos-tlog/src/schema.rs:13` and `counted_used_bytes` `:169`; `prune_checkpoints` is `crates/maos-tlog/src/prune.rs:22` (keeps seven days, `KEEP_ALL_NS` `:18`, then the last row of each UTC day: the delete at `:28-34` is the line to pin); `answer_for` is `since.rs:114-153`, calling `ExpiredNodes::load` at `:144`, with `Unavailable::Abandoned` `:31` and `UnknownOrPruned` `:32`; `verify_consistency` is `proof.rs:185`; `resume` is `resume.rs:114` and its CLI wrapper `crates/maos-cli/src/evidence.rs:215` with the existing flag `--abandon-later-heads`; expiry's range helpers are in `expiry.rs` (`covering_head` `:418`, `retained_inside` `:439`).
- There is no new proof builder: 36.6's `since::answer_for` already reads expired nodes, so the design's earlier worry about proofs across expired blocks is retired.
- Assumption: the cached old frontier is built only if the recorded proof time passes 1 s; the threshold is the design's, not a measured result.
- Decided by the operator, 2026-12-25: OD-8 B. The I1, I2 and I4 witness gaps are not part of this story.
