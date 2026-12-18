---
type: epic
title: "Claims that hold"
parent: initiative-proven-composable-host
covers: [R1]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Claims that hold

## Description

An operator can defend what the Host claims: every outbound path is policy-checked, the door authenticates a named operator, and no Spirit runs unmetered. This is E35 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

An operator can defend what the Host claims: every outbound path is policy-checked, the door authenticates a named operator, and no Spirit runs unmetered.

## Done when

- OKR-1 reads Passable or better: the outbound, operator and metering holes are closed, each with a re-derived witness; Good is all seven named holes closed, two of which E43 closes.
- The `maos verify --offline` control map and `RELEASE-HOLDS.md` show each closed claim, and the failure-mode table exists with a row for every control this epic adds (spine AD-11).
- This epic's kernel ledger nets to zero at its exit (spine AD-1).

## Boundaries

- The two task-acceptance idempotency fixes belong to E43.
- The MCP server face that reuses this epic's TLS listener belongs to E39.
- Assisted setup's default budget belongs to E44; this epic fixes the configuration shape it writes (spine AD-5, AD-15).

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R1)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E35)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-3, AD-4, AD-5, AD-11, AD-15)

## Notes

- Open question: hard refusal at upgrade or a release of warning for an unbudgeted Spirit, and whether the budget rule is wrong for any Spirit class (spine SQ-4, SQ-5); how the kernel ruling is recorded (PRD OQ-6).
