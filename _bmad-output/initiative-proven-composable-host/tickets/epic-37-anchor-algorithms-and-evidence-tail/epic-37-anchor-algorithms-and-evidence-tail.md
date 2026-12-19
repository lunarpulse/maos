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

- Open question: which witness to test against (PRD OQ-10); whether v1.2.0 carries the audit v2 schemas with the manifest bump (spine SQ-3).
