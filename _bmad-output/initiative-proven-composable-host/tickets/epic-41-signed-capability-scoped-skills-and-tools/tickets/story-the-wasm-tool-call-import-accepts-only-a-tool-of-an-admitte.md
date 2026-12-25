---
id: 5
type: story
title: "The WASM tool-call import accepts only a tool of an admitted manifest with arguments that fit its declared schema"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-06]
okrs: [OKR-4]
invariants: [INV-2, INV-3]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, crates/maos-wasm-host/src/host_state.rs, wit/spirit.wit, docs/controls/failure-modes.toml]
after: [4, "38.8"]
refined: false
hitl: false
risk: medium
---

# The WASM tool-call import accepts only a tool of an admitted manifest with arguments that fit its declared schema

## Description

Droppable: the release path and Good do not wait on it, because the WASM runtime test lives in 41.4. After 38.8 builds E38's `tool-call` import, this story gates it on an admitted `tool_server` manifest. E38's tool is a flat name from `foreign_tools` and E41's is a server plus a tool, so no mapping exists today; the plan defines it.

## Requirements

- **E41-REQ-06a — Mapping:** The plan shall define how a flat `foreign_tools` name maps to a server and a tool of an admitted manifest (for example the name equals `<server>.<tool>`) and record the choice.
- **E41-REQ-06b — Gate:** A call for a tool absent from every admitted manifest, for a suspended server, or with arguments that fail the declared schema shall be refused before the Host runs anything.
- **E41-REQ-06c — Unsigned until built:** Until this story lands, every `foreign_tools` name shall be counted unsigned by the inventory (41.6).
- **E41-REQ-06d — No new scope:** The story shall add no `Scope` variant and no WIT change (world `spirit` is untouched, AD-6).

## Acceptance from the design

- The refusal needs no new kernel line; the check lives in the import in `maos-wasm-host` and `maos-bin`.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`
- Must not change: `wit/spirit.wit`, `maos-kernel-core`.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-06b | A tool of no admitted manifest; a suspended server; bad arguments | Refused, no effect at the stub | Fixture guest and loopback stub |
| E41-REQ-06b | An admitted tool with fitting arguments | Reaches the stub once after its decided row | Same |
| E41-REQ-06c | A `foreign_tools` name with no manifest | Counted unsigned | Inventory test |
| Planted red | Gate on the Spirit manifest's table alone | The unadmitted tool passes and the test fails | Planted red |

Verify: Run the import tests (pass), apply the planted edit (the unadmitted case fails), revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#8-seam-s4-narrowing-in-the-kernels-policy-data-and-the-wasm-guest
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (wit, foreign_tools)

## Notes

- The mapping is unconfirmed until 38.8 is built (E38 contract lines for `tool_call` and `foreign_tools`). If 38.8 slips, this story waits.
