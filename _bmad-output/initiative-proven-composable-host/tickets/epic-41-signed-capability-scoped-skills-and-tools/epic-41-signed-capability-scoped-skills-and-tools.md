---
type: epic
title: "Signed, capability-scoped skills and tools"
parent: initiative-proven-composable-host
covers: [R7]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Signed, capability-scoped skills and tools

## Description

An unsigned or over-reaching skill or MCP server is stopped at admission. This is E41 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

An unsigned or over-reaching skill or MCP server is stopped at admission.

## Done when

- OKR-4 reads Passable or better: every admitted skill and MCP server MAOS mediates has a verified signature and a declared capability manifest, and unsigned is refused; Good adds narrowing while the skill runs.
- A runtime test refuses a call outside the manifest for a mediated tool and for a WASM guest (spine AD-14).
- This epic's kernel ledger nets to zero at its exit (spine AD-1).

## Boundaries

- The signature object belongs to E36 and E37.
- The publisher pin it consumes at admission belongs to E35.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R7)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E41)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-2, AD-14)

## Notes

- Open question: whether narrowing covers skills inside CLI Workers, which decides OKR-4's Excellent band (PRD OQ-11).
