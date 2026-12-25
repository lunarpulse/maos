---
id: 4
type: story
title: "The auditor checks that this month extends last month"
parent: epic-36-evidence-core
covers: [E36-REQ-19, E36-REQ-29, E36-REQ-30, E36-REQ-105]
invariants: [INV-4, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md]
after: [3]
refined: true
hitl: false
risk: medium
---

# The auditor checks that this month extends last month

## Description

Lets an auditor who holds last month's signed head check that this month's bundle extends it. An export that names an earlier checkpoint carries the consistency proof, built from the tree store and from the tiles kept at expiry, and answers `evidence_since_unavailable` when the Host cannot honestly produce one. The standalone verifier, given the head the auditor supplies, confirms extension across a lawful scrub, reports `inconsistent_head` for a rewritten history and counts nothing the bundle brings itself. The freshness limit stays printed and is recorded as a claim boundary.

## Requirements

- **E36-REQ-19 — Proof from an earlier head:** WHEN the operator names an earlier checkpoint at export, the Host shall include the proof that the covering checkpoint extends it.
- **E36-REQ-29 — Consistency check:** WHEN given two checkpoints and the proof, the standalone verifier shall verify that the later head extends the earlier head, even across a lawful scrub.
- **E36-REQ-30 — Inconsistency reported:** IF the later head does not extend the earlier head, THEN the standalone verifier shall report an inconsistent head and exit non-zero.
- **E36-REQ-105 — Only the auditor's head counts:** The standalone verifier shall count only an auditor-supplied earlier head as consistency evidence.

## Acceptance from the design

- **Export with an earlier head.** `maosctl audit export-evidence --out ... --since <earlier.note>` reads a note the auditor holds, checks its grammar, origin and signature with the Host's single head verifier, finds its size among the retained `tlog_checkpoint` rows and writes `earlier.note` and `consistency.json` into the bundle (E36-REQ-19). Both are informational members of the signed inventory.
- **The proof.** `consistency.json` is one canonical JSON object followed by one LF with keys `earlier_size`, `head_size` and `proof` (a list of 64-hex node hashes): the RFC 9162 section 2.1.4.1 consistency proof between the two sizes, built from `tlog_node`, the frontier and the nodes and tiles stored at expiry. The Host verifies the proof against its own roots with `maos_tlog::verify_consistency` before it ships it and refuses the export if its own check fails.
- **Equal and larger sizes.** An earlier head of the same size as the bundle head needs no proof (the roots must be equal, else the verifier says `inconsistent_head`); an earlier head larger than the head is refused by the Host with `evidence_since_unavailable`; a smaller one gets the proof.
- **Unavailable.** A size with no retained checkpoint row answers `evidence_since_unavailable` with a reason: `abandoned` (the row sits in `tlog_checkpoint_abandoned` after a resume), `pruned` (older than 7 days and not the one kept for its UTC day) or `unknown` (the Host never signed that size). No bundle is written (E36-REQ-19).
- **Across a lawful scrub.** A scrub changes no leaf and no head, so a head saved before a scrub still gets a proof that verifies after it, in the same bundle that shows the scrubbed row as erased (E36-REQ-29).
- **Inside an expired range.** An earlier head whose size lies inside an expired aligned block (size 3 inside a block of 1,024) gets its proof from the exact tiles stored at expiry.
- **Rewritten history.** When the later head does not extend the earlier one, because the log was rewound by `resume` and then grew differently, or a different history shares the origin, the verifier reports `inconsistent_head` and exits non-zero (E36-REQ-30).
- **Only the auditor's head counts.** An `earlier.note` that travels in the bundle without `--consistent-with` is no evidence: the verifier prints "consistency with an auditor-held head not checked" and the verdict does not change; a note supplied by path counts (E36-REQ-105). A note supplied from inside the bundle is refused as `trust_inside_bundle`.
- **Freshness stays a limit.** The verifier prints `freshness not established` with every verdict; the claim row of story 36.3 gains the sentence that extension shows a later head contains an earlier one and shows nothing about the present (a truncated tail is E37's), and that a Host able to rewrite its own history and every head it ever issued is outside this check.
- **Journey.** Story 36.3's journey gains its last contract step: a second export with `--since` an earlier note saved before the scrub, verified in the clean room with `--consistent-with` (consistent) and, after a planted rewrite, `inconsistent_head`.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (fail closed), `INV-6` (no gaps in implementation)
- Must not change: The standalone verifier, `tools/verify-evidence/verify.py` and the fixture: story 36.1 carries the verifier code for every consistency case; this story reads them and edits neither.
- Must not change: Leaves, heads and receipts: building a proof reads the tree store and changes nothing.
- Must not change: The bundle core already frozen: `consistency.json` and `earlier.note` are informational members the contract lists; the index fields do not change.
- Must not change: The kernel: `maos-kernel-core` gains no tokei line (zero forecast).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-19, E36-REQ-29 | Save head H1 (outside the bundle), scrub a row that H1 covers, grow the log, export with `--since H1`, run the clean-room verifier with `--consistent-with H1` | `consistency.json` holds the proof for the two sizes; the verifier prints `consistent: proof from size N to size M verifies` and exits as it would without the flag | Hermetic test over the real exporter and the verifier. Planted red: rewrite one leaf in the tree store before the proof: the verifier prints `INCONSISTENT` and the test asserts it |
| E36-REQ-30 | `resume` to an earlier head, append different rows, export, verify with `--consistent-with` the abandoned head | `inconsistent_head`, non-zero exit; the Host's own `--since` for that abandoned head answers `evidence_since_unavailable` with reason `abandoned` | Test with both sides. Planted red: let `--since` accept an abandoned head: the second assertion fails |
| E36-REQ-105 | Export with `--since` and verify with and without `--consistent-with`; supply a note from inside the bundle | Without the flag the verifier prints `consistency with an auditor-held head not checked` and counts nothing; with a path outside the bundle it counts; a path inside the bundle gives `trust_inside_bundle` | Verifier runs over one bundle. Planted red: none for the Host; the verifier side is story 36.1's and its fixture cases are re-run unchanged |
| Expired subtree | Retain a head of size 3, expire the block of 1,024 containing it (story 36.2-B2), export with `--since` that head | The proof is built from the stored tiles and verifies; with the tiles deleted the export refuses with an internal error and no bundle | Test on the stored tiles. Planted red: build the proof from `tlog_node` alone: the proof does not verify against the size-3 root and the test fails |
| Unavailable | `--since` a note whose size is in `tlog_checkpoint_abandoned`; one pruned by the 7-day rule; one the Host never signed; one larger than the head | `evidence_since_unavailable` with reason `abandoned`, `pruned`, `unknown`, `unknown`; no bundle | Test per reason. Planted red: ignore the abandoned table: the first case produces a bundle and the test fails |
| Proof self-check | Inject a wrong node into the stored data before the export | The Host's own `verify_consistency` fails and the export is refused; nothing is published | Fault-injection test. Planted red: skip the self-check: a bundle with a bad proof is published and the verifier is the only thing that notices |
| Equal size | `--since` the note of the head itself; `--since` a note of the same size with another root | The first needs no proof file and the verifier says consistent; the second makes the verifier say `inconsistent_head` | Two runs. Planted red: write a proof file for equal sizes: the file shape is rejected by the verifier and the test fails |
| Claim row | Read the freshness and consistency boundary sentences in the story-36.3 section of `RELEASE-HOLDS.md` | The sentences exist and name E37 as the owner of tail truncation | Text test. Planted red: delete the sentence: the test fails |

Verify: Save a head, scrub a covered row, export with `--since` that head and run the standalone verifier with `--consistent-with` it: see `consistent`; rewind with `resume`, append different rows and see `inconsistent_head` and a non-zero exit; ask `--since` for an abandoned or pruned head and see `evidence_since_unavailable`; run the verifier without the flag and see consistency reported as not checked.

## Code grounding

Opened in `/mnt/build/wt/36.2A` (HEAD `b6a9613a`, stories 36.1, 36.2-A and 36.2-C merged; uncommitted edits in `maos-tlog` and `log_connection.rs` were present when read, so lines in those files may move); lines are those of that tree on 2026-12-25. Where this story adds code the list names the file to create.

- `crates/maos-tlog/src/proof.rs:10` `NodeSource`, `:103` `consistency_proof`, `:185` `verify_consistency`; `crates/maos-tlog/src/store.rs:206` `StoreNodes` (store-backed node source over `tlog_node` and the leaf source), `:199` `LeafSource`; `tree.rs:197` `aligned_decomposition`: the proof builder and checker, already built by 36.2-A.
- `crates/maos-tlog/src/schema.rs:78-89` `tlog_expired` (`tiles`), `:90-110` `tlog_checkpoint` and `tlog_checkpoint_abandoned`: the stored material and the checkpoint rows `--since` looks up; the 7-day then daily pruning is built in story 36.2-D.
- The export command and bundle writer of story 36.3 (`crates/maos-cli/src/subcommands.rs` `AuditQuery`, the door verb, the exporter module): this story adds the `--since` flag, `earlier.note` and `consistency.json`; story 36.2-D's store-side lookup of an earlier head is its only inbound call.
- `tools/verify-evidence/verify.py:345` `verify_consistency`, `:2039-2085` `_consistency` (note grammar, origin, head policy, size comparison, `consistency.json` shape, `evidence_required_missing`, `inconsistent_head`), `:1426-1480` the path rule that refuses a note inside the bundle, `:1613` the call; `tools/verify-evidence/README.md`: read only.
- `crates/maos-audit/src/note.rs:144` `verify_head`: how the Host checks the note the auditor supplies.
- `RELEASE-HOLDS.md` the story-36.3 section: one sentence added (REQ-55 says the story that opens a claim edits its row).
- `crates/maos-journey-test/tests/evidence_core_36.rs` (created by story 36.3): the final step.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-4--the-bundle-receipts-and-accounting-ad-28-ad-34 (C-4, AD-28, AD-34)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-5--the-standalone-verifier-ad-29 (C-5, AD-29)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-6--retention-expiry-and-the-disk-bound-ad-30 (C-6, AD-30)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (verifier.consistency, evidence_bundle)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.4.
- Decision (architect, 2026-12-25, contract v1.6.0 `r8_since_and_pruning`, proposed by Sofia and confirmed): the contract names three reasons for `evidence_since_unavailable` only by example (`abandoned` in `signer_state`, `pruned` in `tree_store.checkpoint_retention`). `unknown` for a size the Host never signed or one above the head is added here; it needs the one error-catalog row and no frozen byte.
- Design decision kept (Sofia, 2026-12-23): story 36.1 carries the verifier code the fixture needs for the consistency cases; this story owns E36-REQ-19, -29, -30 and -105 on a real export and restates none of the verifier's logic.
- Assumption: a `--since` note is a note this Host signed and the auditor kept; the Host verifies it under its own pinned keys. A note signed by a retired key is accepted if the trust file still pins it; a note under another origin is refused as `origin_mismatch`.
- Limit stated, not closed: a Host that restores its database and signer state together presents one consistent history; extension cannot show that. That is the paired-restore silent fork of the claim row.
