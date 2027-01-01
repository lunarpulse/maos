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

- Decided by the operator, 2026-12-25 (all nine rows of the register, [design section 3](arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#3-operator-decisions), each as the architect and the independent review FableSkills recommended): **OD-1 C** (operator keys count; a ledger flag for entries signed on this Host; two figures), **OD-2 D** (closed with no warning release, made loud: boot summary line, preflight findings, `adopt`), **OD-3 A** (stdio MCP servers refused), **OD-4 A** (PRD OQ-11: no per-skill narrowing inside Workers is claimed; Good is claimed; Excellent stays not claimed and unworded until the spike), **OD-5 D** (no special path for authored skills), **OD-6 C** (pins removal and the operator revoke command), **OD-7 A** (300 s projected descriptor check, in-memory suspension), **OD-8 B** (no kernel deletion needed), **OD-9 A** (no schema crate).
- Decided by the operator, 2027-01-01: v1.2.0 shipped without E41. OD-2 D applies to the next release on the same terms: closed, no warning release, made loud (boot summary line, preflight findings, `adopt`).
- Decided by the operator, 2027-01-01: 38.8 is built after PR #111 and the boot wiring, with its `maos-bin` side. A `foreign_tools` name counts unsigned until 41.5, so 41.5 is droppable only while no Host names a foreign tool.
- Question closed by OD-4 A: whether narrowing covers skills inside CLI Workers (PRD OQ-11); Excellent is not claimed in the E41 release.
- Decision (architect, 2026-12-25; not an operator ruling; PRD OQ-11 names Winston as owner): token narrowing does not cover skills inside CLI Workers. The Host cannot see a Worker's skill activation, and the Worker CLI loads, reloads and runs skills from its own home (design, section 9). The E41 release claims Good; Excellent stays "not claimed" and is not re-worded before the spike 41.7 reports (the reviewer's correction of v1.0.0). The operator ratifies the band at inception (PRD OQ-4) and decides OD-4.
- Decision (architect, 2026-12-25; not an operator ruling): "while the skill runs" is the life of a Spirit that lists the skill for native and WASM Spirits, because the Host never sees a skill start or stop; for a mediated MCP call the window is the call. The design says so rather than claiming per-activation narrowing.
- Design: [arch-epic-epic-41-signed-capability-scoped-skills-and-tools](arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md), revision 1.2.0 (checked against main on 2027-01-01), after the independent review FableSkills (twelve findings, all taken; section 18 of the design). Nine entries, 41.0 to 41.8; the release path is 41.0, 41.1, 41.2, 41.3, 41.4, 41.6 and 41.8 (seven, the PRD's size); 41.5 (WASM tool-call import, after 38.8) is droppable and 41.7 (the OQ-11 spike) is deferrable. Kernel forecast 0 for every slice; the exit test is path-scoped (no E41 commit touches `crates/maos-kernel-core/` or the baseline). Nine operator decisions (OD-1 to OD-9) are decided, as above.
- Design (v1.1.0): narrowing is done in the kernel's own per-pid policy data from `maos-bin` after admission, for the four enforceable capability kinds only, so every mint path (the schedule watchdog's included) and every older token is bound; the hot-swap path and the session authority hole are fixed on main (PR #82), and the direct shell mint is release hold `shell-mint.a`.
- Refinement: all nine slices, 41.0 to 41.8, are written as story files (41.5 and 41.7 are shorter), anchored to main at `6c84279b` (2027-01-01).
- Decided by the operator, 2027-01-01: the Requirements and Verification of all nine stories, 41.0 to 41.8, as of commit `52d9f4f0`, are **approved** (`refined: true`). The build starts at 41.0 after the E39 pull request. These documents reach main before or with the first E41 code, so that 41.0's fixture is frozen before any code. The recorded `tools/list` answers that 41.3 needs are not supplied yet; its plan checkpoint asks for them.
- Source conflict: the PRD's saved note says "token narrowed to the manifest while the skill runs"; the spine (AD-14) says the invocation holds "only authority within the manifest" at the mint seam. The design keeps both by narrowing at launch for a Spirit that lists skills and per call for a mediated tool.
