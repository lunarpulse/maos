---
type: epic
title: "Reachable from other substrates"
parent: initiative-proven-composable-host
covers: [R5]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Reachable from other substrates

## Description

Another substrate can run a task on a MAOS agent and see its state. This is E39 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

Another substrate can run a task on a MAOS agent and see its state.

## Done when

- Delivers the candidate real case for OKR-3: a foreign agent hosted, governed and called from outside over MCP or A2A, leaving a verifiable evidence bundle. The grade is read at E40's exit.
- An outside caller sees a halt as a needs-input state, not a timeout, and signed Agent Card verification is enforced.

## Boundaries

- Hosting the agent belongs to E38.
- Export and the cloud registry belong to E40.
- Halt accuracy and the stop bound belong to E42; this epic only carries the states.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R5)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E39)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-4, AD-7, AD-13)

## Notes

- Open question: band sharpening at inception (PRD OQ-4).
