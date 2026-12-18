---
type: epic
title: "Assisted setup"
parent: initiative-proven-composable-host
covers: [R10]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Assisted setup

## Description

An operator gets from an empty machine to a ready-to-use environment. This is E44 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

An operator gets from an empty machine to a ready-to-use environment.

## Done when

- OKR-8 reads Passable or better: an agent following the setup skill with defaults reaches an environment that passes its own check, with no manual step outside the skill; Good is 30 minutes or less on a timed clean-machine run.
- The environment it assembles uses the hardened door, policy and metering, and writes an explicit default budget (spine AD-5).
- Setup time has no earlier measurement, so this epic's first timed run is the baseline later hardening is compared against.

## Boundaries

- The door, policy and metering themselves belong to E35.
- The bootstrap mechanism is decided at this epic's inception, not here.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R10)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E44)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-5, AD-12, AD-15)

## Notes

- Open question: how an agent helps before a Host exists, what "connection red tapes" means, and the epic's size (PRD OQ-1, OQ-2, OQ-3).
