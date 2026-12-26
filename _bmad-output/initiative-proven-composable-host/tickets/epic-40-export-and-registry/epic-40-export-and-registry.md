---
type: epic
title: "Export and registry"
parent: initiative-proven-composable-host
covers: [R6]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
refined: false
risk: high
---

# Export and registry

## Description

A Spirit can leave the Host, and a cloud control plane can see the Host. This is E40 in the PRD's epic map; its saved notes there seed its refinement.

## Outcome

A Spirit can leave the Host, and a cloud control plane can see the Host.

## Done when

- OKR-3 reads Good: three real cases across two protocols, scored against the golden set by the operator, a user and an LLM judge at this epic's exit.
- An exported Spirit image runs on another runtime, and a registry quarantine stops the agent locally through the shared stop sequence (spine AD-13).

## Boundaries

- An exported Spirit is governed by the runtime that runs it, not by this Host.
- Hosting and the outside-caller face belong to E38 and E39.
- The stop sequence itself belongs to E42.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, section Requirements (R6)
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, section Epic map (E40)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-2, AD-5, AD-13)

## Notes

- Decided by the operator, 2026-12-25: no cloud registry (the MAOS feed only), so the outcome "a cloud control plane can see the Host" is recorded **NOT MET** and is never reworded as met; the stop-source rule is mark-and-keep-running (OD-2 A); the judges are the operator, one named person and a capped LLM judge (OD-3 A; the named person is not yet given and the score kit waits on it); the exit is hermetic with AgentCore's container-contract test (OD-4 A); the exemplar is a model-free wasm Spirit and R6 is marked **partly met** (OD-5 A).
- Open question: whether four stories is one epic (PRD OQ-16).
