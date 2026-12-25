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
- Decision (architect, 2026-12-25; not an operator ruling; PRD OQ-11 names Winston as owner): token narrowing does not cover skills inside CLI Workers. The Host cannot see a Worker's skill activation, and the Worker CLI loads, reloads and runs skills from its own home (design, section 9). v1.2.0 claims Good; Excellent is re-worded as host-provisioned skills in a per-run home and is claimed only after the spike E41.7 shows it for the supported Worker CLIs. The operator ratifies the band at inception (PRD OQ-4) and decides OD-4.
- Decision (architect, 2026-12-25; not an operator ruling): "while the skill runs" is the life of a Spirit that lists the skill for native and WASM Spirits, because the Host never sees a skill start or stop; for a mediated MCP call the window is the call. The design says so rather than claiming per-activation narrowing.
- Design: [arch-epic-epic-41-signed-capability-scoped-skills-and-tools](arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md), version 1.0.0, nine slices (E41.0 to E41.8; the PRD sizes the epic at 7, range 5 to 10), kernel forecast 0 for every slice. Nine operator decisions (OD-1 to OD-9) are open with the architect's recommendation; none is decided.
- Refinement: slices 0 to 3 are written as full story files (`refined: false` until the operator approves their Requirements and Verification), anchored to the main tree at HEAD 0ebb5961 and the signature object in `/mnt/build/wt/36.6` at HEAD 5af52a76. Slices 4 to 8 stay thin entries in `tickets/tickets.toml`.
- Source conflict: the PRD's saved note says "token narrowed to the manifest while the skill runs"; the spine (AD-14) says the invocation holds "only authority within the manifest" at the mint seam. The design keeps both by narrowing at launch for a Spirit that lists skills and per call for a mediated tool.
