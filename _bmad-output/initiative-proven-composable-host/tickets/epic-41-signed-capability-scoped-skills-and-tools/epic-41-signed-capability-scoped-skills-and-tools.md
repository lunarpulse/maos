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
- Decision (architect, 2026-12-25; not an operator ruling; PRD OQ-11 names Winston as owner): token narrowing does not cover skills inside CLI Workers. The Host cannot see a Worker's skill activation, and the Worker CLI loads, reloads and runs skills from its own home (design, section 9). v1.2.0 claims Good; Excellent stays "not claimed" and is not re-worded before the spike 41.7 reports (the reviewer's correction of v1.0.0). The operator ratifies the band at inception (PRD OQ-4) and decides OD-4.
- Decision (architect, 2026-12-25; not an operator ruling): "while the skill runs" is the life of a Spirit that lists the skill for native and WASM Spirits, because the Host never sees a skill start or stop; for a mediated MCP call the window is the call. The design says so rather than claiming per-activation narrowing.
- Design: [arch-epic-epic-41-signed-capability-scoped-skills-and-tools](arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md), version 1.1.0 after the independent review FableSkills (twelve findings, all taken; section 18 of the design). Nine entries, 41.0 to 41.8; the release path is 41.0, 41.1, 41.2, 41.3, 41.4, 41.6 and 41.8 (seven, the PRD's size); 41.5 (WASM tool-call import, after 38.8) is droppable and 41.7 (the OQ-11 spike) is deferrable. Kernel forecast 0 for every slice; the exit test is path-scoped (no E41 commit touches `crates/maos-kernel-core/` or the baseline). Nine operator decisions (OD-1 to OD-9) are open with the architect's and the reviewer's recommendation; none is decided.
- Design (v1.1.0): narrowing is done in the kernel's own per-pid policy data from `maos-bin` after admission, for the four enforceable capability kinds only, so every mint path (the schedule watchdog's included) and every older token is bound; the hot-swap path, the session authority hole and the direct shell mint are fixed outside the epic by `SkillGateFix` and treated as landed.
- Refinement: slices 41.0 to 41.3 are written as full story files (`refined: false` until the operator approves their Requirements and Verification), anchored to the main tree at HEAD 0ebb5961 and the signature object in `/mnt/build/wt/36.6` at HEAD 5af52a76. 41.4 to 41.8 stay thin entries in `tickets/tickets.toml`.
- Source conflict: the PRD's saved note says "token narrowed to the manifest while the skill runs"; the spine (AD-14) says the invocation holds "only authority within the manifest" at the mint seam. The design keeps both by narrowing at launch for a Spirit that lists skills and per call for a mediated tool.
