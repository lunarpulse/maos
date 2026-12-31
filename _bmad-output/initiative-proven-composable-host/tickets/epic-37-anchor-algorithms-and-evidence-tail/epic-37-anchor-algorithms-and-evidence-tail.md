---
type: epic
title: "Anchor, algorithms and evidence tail"
parent: initiative-proven-composable-host
covers: [R3]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: medium
---

# Anchor, algorithms and evidence tail

## Description

A checkpoint carries an outside witness cosignature, and signatures name their algorithm from a set. This is E37 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

A checkpoint carries an outside witness cosignature, and signatures name their algorithm from a set.

## Done when

- OKR-2 reads Good: an external witness cosignature verifies offline and a truncated tail is detected in test.
- E36's verifier fixture still passes unchanged, a checkpoint written while the witness is unreachable is marked as not externally witnessed, and an inclusion proof exports in a format another tool reads. The cost of witnessing on log write latency and disk growth is not established here and nothing may claim it: hold 37.l stands until the backlog's run is done.

## Boundaries

- The shared signature object, its Ed25519 implementation, policy enforcement and the day-one checkpoint encoding with its fixture belong to E36; this epic extends the algorithm set.
- Skill and tool signatures reuse E36's signature object and this epic's algorithm set but belong to E41.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R3)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E37)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-2, AD-6, AD-10)

## Notes

- Decided by the operator, 2026-12-25 (all eight rows of the register, [design section 3](arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#3-operator-decisions), each as the architect and the independent review FableAnchor recommended): **OD-1 A** (PRD OQ-10, first half): a pinned reference witness (litewitness) runs in CI for every automated test, plus one recorded run against a witness on the witness-network testing or staging list; the production witness is named by the operator in configuration. **OD-2 E** (PRD OQ-10, second half): ML-DSA-44 is verified everywhere now (standalone verifier, Rust, witness type 0x06 lines, trust v2 and v2 manifests read); Host signing comes later. **OD-3**: the `ml-dsa` crate pinned `=0.1.3`, verification only. **OD-4a** (spine SQ-3): yes, v1.2.0 carries ML-DSA-44 verification and the reading of the audit v2 schemas. **OD-4b**: no, Host signing and the v2 writers are not in v1.2.0; story 37.11 is deferred to the next minor. **OD-5 A**: receipt export is one `c2sp.org/tlog-proof` per logged row under the name inclusion-proof export. **OD-6**: yes, Go and torchwood as CI-only tooling. **OD-7**: the I1 Worker-launch rule is decided outside E37. **OD-8 B**: the I1, I2 and I4 witness gaps move to the invariant-ledger owner 21-10 under OKR-1; E37 is eleven stories plus the deferred signing story.
- Decided by the operator, 2026-12-25 (OD-8 B): the I1, I2 and I4 witness gaps are not E37 work. The hand-over, with the code facts this epic found, is a note in `_bmad-output/implementation-artifacts/21-10-invariant-ledger-proofs.md`; the release journey does not wait on them.
- Source conflict (settled by OD-4a and OD-4b): the question this Note replaced said v1.2.0 carries "the audit v2 schemas with the manifest bump"; spine AD-6 puts the Spirit manifest bump (schema 10) in E38's first story and only the audit segment and bundle v2 schemas here, so the ruling covers the audit v2 schemas alone: reading yes, writing no.
- Source conflict (settled by OD-8 B): PRD Epic map E37 saves the witness gaps on I1, I2 and I4 for this epic; the Outcome and Done when above do not mention them. They go to 21-10.
- Source conflict (settled by OD-5 A): Done when says an inclusion proof exports in a format another tool reads; the PRD does not define the word and the record in the exported proof is MAOS-only and unauthenticated. The operator ruled the name inclusion-proof export; the PRD and Done when sentences still say receipts and should be amended to match, which this Note records and does not do.
- Decision (architect, 2026-12-25; not an operator ruling): the anchor is the C2SP witness protocol (tlog-witness v1.1.0, cosignatures per tlog-cosignature v1.1.0); cosignatures ride as extra signature lines of the stored checkpoint note; the witness policy is a C2SP tlog-policy file read by a new verifier flag; there is no bundle schema bump, so E36's fixture and verifier are untouched. Each witness runs on a thread and a read connection of its own, so an unreachable, hung or hostile witness never blocks an append, a head or another witness. Reasons and alternatives are in the design, sections 2 and 4.
- Decision (architect, 2026-12-25; not an operator ruling): a quorum alone does not catch a log cut back to a head it had witnessed; the export refreshes its head once, and the auditor's `--witnessed-after` turns a stale cosignature into the class `witness_stale` (design, section 9).
- Decision (architect, 2026-12-25; not an operator ruling): E37 does not claim OKR-2 Excellent. An outside tool can verify the cosigned checkpoint and an inclusion proof, not the rows, whose leaf rules are MAOS-specific; the proposed Good band is in the design contract's `measurement` and the operator ratifies it at inception (PRD OQ-4).
- Dropped: 37.11 (Host ML-DSA-44 signing and the v2 writers), moved to the backlog by the operator, 2026-12-30: `_bmad-output/backlog/tickets.toml`, entry 1. It was deferred to the minor release after v1.2.0 on 2026-12-25 (OD-4b B). E37 no longer owns E37-REQ-12; no other story of this epic depends on it. The dropped entry stays in this epic's table so its id is not reused.
- Refinement: stories 37.0 to 37.5 are written as full story files (`refined: false` until the operator approves their Requirements and Verification), anchored to the worktree `/mnt/build/wt/36.6` at HEAD 5af52a76. 37.6 to 37.11 stay thin entries.
- Decision (operator, 2026-12-31): after the retrospective (verdict `rejected`), the epic is replanned with 37.12 to 37.14. It closes when those three are done, 37.3 to 37.5 are approved and the retrospective is judged again.
- Decision (operator, 2026-12-31): the Requirements and Verification of 37.0 to 37.2 are approved. 37.3 to 37.5 wait for the fixes of 37.12 and 37.13.
- Decision (operator, 2026-12-31): the fixes of retrospective actions A1 to A5 are conditions of the v1.2.0 tag.
- Decision (operator, 2026-12-31, later; replaces the line above): only F17 and F18 are conditions of the v1.2.0 tag. They land before 37.12, in their own change. Witnessing ships as a preview until 37.12 and 37.13 are done.
- Decision (operator, 2026-12-31): 37.13 and 37.14 each follow 37.12, which shares code with both; they do not depend on each other.
- Dropped: 37.9 (the paired cost run), moved to the backlog by the operator, 2026-12-31, as not needed now: `_bmad-output/backlog/tickets.toml`, entry 2. The harness mode is built and merged and two of eight sessions pass, which is no verdict. E37 no longer owns E37-REQ-10, and the dropped entry stays in this epic's table so its id is not reused.
- Decision (operator, 2026-12-31, retrospective F25): the backfill runs of 37.9 use E36's amended floors, +30% append P99 and -15% committed appends per second.
- Decision (operator, 2026-12-31): the OKR-2 Good band is ratified or changed when the retrospective is judged again. This replaces the ruling of the same day that it follows the 37.9 result.
- Source conflict: E37-REQ-04g says `store_bytes` equals `counted_used_bytes`; the design and the 37.3 test exclude note bytes from `counted_used_bytes` (retrospective F29). Correct the clause before 37.3 is approved.
