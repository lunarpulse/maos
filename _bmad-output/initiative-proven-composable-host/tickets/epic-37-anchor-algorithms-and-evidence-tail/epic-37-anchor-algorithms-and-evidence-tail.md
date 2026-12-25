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

- Open question: which witness to test against (PRD OQ-10) is operator decision OD-1 and whether ML-DSA-44 is required on day one (PRD OQ-10) is OD-2, with options, evidence and a recommendation in the [design](arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md#3-operator-decisions). Still open and not decided for the operator: OD-1 witness, OD-2 ML-DSA-44 on day one, OD-3 the ML-DSA library as a new dependency, OD-4 whether v1.2.0 carries the audit v2 schemas (spine SQ-3), OD-5 what receipt export means and its format, OD-6 Go and torchwood as CI tooling, OD-7 the I1 Worker-launch rule, OD-8 the slice count.
- Source conflict: the question above said v1.2.0 carries "the audit v2 schemas with the manifest bump"; spine AD-6 puts the Spirit manifest bump (schema 10) in E38's first story and only the audit segment and bundle v2 schemas here, so OD-4 asks about the audit v2 schemas alone.
- Source conflict: PRD Epic map E37 saves the witness gaps on I1, I2 and I4 for this epic; the Outcome and Done when above do not mention them. Stories 37.14 to 37.16 carry them, apart from the anchor lane, and OD-8 asks whether they stay here.
- Decision (architect, 2026-12-25; not an operator ruling): the anchor is the C2SP witness protocol (tlog-witness v1.1.0, cosignatures per tlog-cosignature v1.1.0), cosignatures ride as extra signature lines of the stored checkpoint note, the witness policy is a C2SP tlog-policy file read by a new verifier flag, and there is no bundle schema bump, so E36's fixture and verifier are untouched; the witness call runs on its own thread and an unreachable, hung or hostile witness never blocks an append or a head. Reasons and the alternatives compared are in the design, sections 2 and 4.
- Decision (architect, 2026-12-25; not an operator ruling): the epic is cut into eighteen stories, 37.0 to 37.17, table order is build order. The golden set freezes first (37.0), E36's fixture passing unchanged is its own gate (37.1), and write latency and disk growth with witnessing on are measured under E36's unchanged rule (37.13). The PRD sizes the epic at about 10; this is the architect's cut and OD-8 asks the operator.
- Decision (architect, 2026-12-25; not an operator ruling): E37 does not claim OKR-2 Excellent. An outside tool can verify the cosigned checkpoint and a receipt's inclusion, not the rows, whose leaf rules are MAOS-specific; the proposed Good band is in the design contract's `measurement` and the operator ratifies it at inception (PRD OQ-4).
