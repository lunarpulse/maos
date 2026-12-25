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
- E36's verifier fixture still passes unchanged, a checkpoint written while the witness is unreachable is marked as not externally witnessed, receipts export in a format another tool reads, and log write latency and disk growth stay within E36's baseline with witnessing on.

## Boundaries

- The shared signature object, its Ed25519 implementation, policy enforcement and the day-one checkpoint encoding with its fixture belong to E36; this epic extends the algorithm set.
- Skill and tool signatures reuse E36's signature object and this epic's algorithm set but belong to E41.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R3)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E37)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-2, AD-6, AD-10)

## Notes

- Open question (not decided for the operator; design v1.1.0, after the independent review FableAnchor, [section 3](arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#3-operator-decisions) has options, evidence and both recommendations): OD-1 which witness to test against (PRD OQ-10), OD-2 ML-DSA-44 on day one (PRD OQ-10; the review adds the option verify everywhere now and sign later), OD-3 the ML-DSA library as a new dependency (with the RustSec evidence), OD-4a whether v1.2.0 carries ML-DSA-44 verification and the audit v2 reading and OD-4b whether it carries Host signing and the v2 writers (spine SQ-3, split), OD-5 what receipt export means, its honest name (inclusion-proof export) and its format, OD-6 Go and torchwood as CI tooling, OD-7 the I1 Worker-launch rule (recommended to be decided outside E37), OD-8 who owns the I1, I2 and I4 witness gaps and the slice count.
- Source conflict: the question this Note replaced said v1.2.0 carries "the audit v2 schemas with the manifest bump"; spine AD-6 puts the Spirit manifest bump (schema 10) in E38's first story and only the audit segment and bundle v2 schemas here, so OD-4a and OD-4b ask about the audit v2 schemas alone.
- Source conflict: PRD Epic map E37 saves the witness gaps on I1, I2 and I4 for this epic; the Outcome and Done when above do not mention them. They are not stories here: they are invariant-test witnesses owned by 21-10 under OKR-1 and are left to OD-7 and OD-8, and the release journey does not wait on them.
- Source conflict: Done when says receipts export in a format another tool reads; the PRD does not define the word and the record in the exported proof is MAOS-only and unauthenticated, so the design calls it an inclusion-proof export and OD-5 asks the operator to amend the sentence.
- Decision (architect, 2026-12-25; not an operator ruling): the anchor is the C2SP witness protocol (tlog-witness v1.1.0, cosignatures per tlog-cosignature v1.1.0); cosignatures ride as extra signature lines of the stored checkpoint note; the witness policy is a C2SP tlog-policy file read by a new verifier flag; there is no bundle schema bump, so E36's fixture and verifier are untouched. Each witness runs on a thread and a read connection of its own, so an unreachable, hung or hostile witness never blocks an append, a head or another witness. Reasons and the alternatives compared are in the design, sections 2 and 4.
- Decision (architect, 2026-12-25; not an operator ruling): a quorum alone does not catch a log cut back to a head it had witnessed; the export refreshes its head once, and the auditor's `--witnessed-after` turns a stale cosignature into the class `witness_stale` (design, section 9).
- Decision (architect, 2026-12-25; not an operator ruling): the epic is cut into eleven stories and one deferrable, 37.0 to 37.11, table order is build order. The golden set, the E36 pin and the fixture-unchanged gate are one first story (37.0); write latency and disk growth with witnessing on are measured under E36's unchanged rule (37.9); Host ML-DSA signing and the v2 writers are the one deferrable story (37.11). The PRD sizes the epic at about 10.
- Decision (architect, 2026-12-25; not an operator ruling): E37 does not claim OKR-2 Excellent. An outside tool can verify the cosigned checkpoint and an inclusion proof, not the rows, whose leaf rules are MAOS-specific; the proposed Good band is in the design contract's `measurement` and the operator ratifies it at inception (PRD OQ-4).
