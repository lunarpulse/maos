---
type: epic
title: "Evidence core"
parent: initiative-proven-composable-host
covers: [R2]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: medium
---

# Evidence core

## Description

An auditor can verify a Host's log offline up to a signed head, with no outside party needed. This is E36 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

An auditor can verify a Host's log offline up to a signed head, with no outside party needed.

## Done when

- OKR-2 reads Passable: 100% of logged actions verify offline up to the latest signed checkpoint with the project's standalone verifier, with log write latency and disk growth measured against a baseline taken before this epic's first story.
- An evidence bundle from a real Host run of a native Spirit verifies on a machine that is not the Host, replay verifies signatures, and the checkpoint encoding ships with an offline verifier fixture that E37 must keep passing (spine AD-2, AD-10). The foreign-agent bundle is verified at E40's exit.

## Boundaries

- Outside witness cosignatures, a second signature algorithm, receipt export and the I1, I2, I4 witness gaps belong to E37.
- The task store belongs to E43.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R2)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E36)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-2, AD-10)

## Notes

- Open question: none of its own; band sharpening at inception (PRD OQ-4).
- Assumption: a native Spirit's run on a real Host counts as the real case for OKR-2 at this epic's exit.
