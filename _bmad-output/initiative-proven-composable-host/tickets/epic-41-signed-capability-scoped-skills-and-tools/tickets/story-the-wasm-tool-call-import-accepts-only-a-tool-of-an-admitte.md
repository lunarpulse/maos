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

Droppable: the release path and Good do not wait on it, because the WASM runtime test lives in 41.4. After 38.8 builds the `tool-call` import, this story gates it on an admitted `tool_server` manifest. The operator ruled on 2026-12-31 that the call runs on the Host's MCP client, and that a `[host.foreign_tools]` entry also names the server and the tool. On 2027-01-01 the operator ruled that 38.8 is built after PR #111 and the boot wiring, with its `maos-bin` side; it is work in progress on `pch/e38d` (`2d9df057`). This story is droppable only while no Host names a foreign tool, because every such name is counted unsigned until it lands.

## Requirements

- **E41-REQ-06a — Mapping:** The gate shall take the server and the tool that the `foreign_tools` entry names (38.8 adds the two fields) and require an admitted manifest of that server that lists the tool.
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
| E41-REQ-06c | A `foreign_tools` name before this story lands | Counted unsigned | Inventory test |
| Planted red | Gate on the Spirit manifest's table alone | The unadmitted tool passes and the test fails | Planted red |

Verify: Run the import tests (pass), apply the planted edit (the unadmitted case fails), revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#8-seam-s4-narrowing-in-the-kernels-policy-data-and-the-wasm-guest
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (wit, foreign_tools)

## Notes

- On main the Host refuses a component that imports `tool-call` (`crates/maos-wasm-host/src/compile.rs:98-110`) and `foreign_tools` takes `cost` alone. On `pch/e38d` the entry names `server` and `tool`, admission adds them to the guest's `mcp.call` scopes and `mcp_live::tool_clients` sends the call; 41.3's gate covers those clients.
