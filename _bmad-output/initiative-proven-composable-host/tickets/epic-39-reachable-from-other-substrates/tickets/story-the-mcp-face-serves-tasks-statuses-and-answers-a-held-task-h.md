---
id: 7
type: story
title: "The MCP face serves Tasks statuses and answers a held task honestly"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-08]
okrs: [OKR-3]
invariants: [INV-2, INV-5, INV-6, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-mcp-server/src, crates/maos-reach/src, crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/halt_carry.rs]
after: [6, '43.6']
refined: false
hitl: false
risk: high
---

# The MCP face serves Tasks statuses and answers a held task honestly

## Description

Add `tasks/get`, `tasks/update` and `tasks/cancel` over the table, within the extension's MUSTs: `Mcp-Name` equals `taskId`; `tasks/get` returns the status with `ttlMs` equal to the store's result retention (never null), `result` for `completed` (with `isError: true` and the fixed phrase and `structuredContent {reason, retry}` for a task that ran and ended abnormally), a JSON-RPC `error` (-32603 with `data`) for `failed` pre-dispatch refusals, and for a held task `inputRequests` that is empty unless the client declared elicitation and one fieldless elicitation entry when it did; `tasks/update` is acknowledged with the empty result, writes one `task.<id>:caller_input_ignored` row per task and changes nothing; `tasks/cancel` is acknowledged with the empty result, writes one `task.<id>:cancel_ignored` row and leaves the status unchanged. Lookups are by (origin mcp, actor); a stranger's id and an absent id answer alike. Terminal results carry `replayUntil` in `_meta['maos.reach/replay-until']`. The first terminal word is settled as in 39.2. Add the MCP halves of `reach_caller_input`.

## Requirements

- **E39-REQ-08a — Statuses within the MUSTs:** `tasks/get` shall return the table's status; a pre-dispatch refusal shall be `failed` with a `-32603` error and `data {reason, retry}`; a task that ran and ended abnormally shall be `completed` with `isError: true`; no code in `-32000..-32099` shall be allocated.
- **E39-REQ-08b — ttl and headers:** `ttlMs` shall be the store's result retention and never null; `Mcp-Name` shall equal `taskId` on the task methods, else `-32020`.
- **E39-REQ-08c — Held task:** A held task shall read `input_required` with `inputRequests` empty unless the client declared elicitation, then one fieldless entry; a `tasks/update` shall be acknowledged, write one `caller_input_ignored` row per task and change nothing.
- **E39-REQ-08d — Cancel:** `tasks/cancel` shall be acknowledged with the empty result, write one `cancel_ignored` row per task and leave the status unchanged.
- **E39-REQ-08e — Owner binding:** Lookups shall be by (origin `mcp`, actor); a stranger's id, an absent id and a same-name caller of the other face shall answer alike.
- **E39-REQ-08f — Sticky:** The first terminal word shall be settled as in 39.2; terminal results shall carry `replayUntil` in `_meta['maos.reach/replay-until']`.

## Acceptance from the design

- A cross-wire test compares the A2A word with the MCP class for every table row.
- Whether a client renders an elicitation with no fields is observed, not assumed (39.9 sees the extension's client do it).
- The MCP halves of `reach_caller_input` are added.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-5`, `INV-6`, `INV-11`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

Over a real connection, with the extension's own client where OD-4 allows and an in-repo client otherwise: beside the halt of the operator's own task on real Mira another caller's task is served and never told a hold; a held task of a scripted Spirit reads `input_required` with empty `inputRequests` (no elicitation declared) and with one fieldless entry (declared); an update changes neither task nor halt and writes one row; the door's resolution is the only way the next `tasks/get` changes; `tasks/cancel` is acknowledged and the status is unchanged with one row; a pre-dispatch refusal is `failed` with -32603; an abnormal end is `completed` with `isError`; `ttlMs` is 2592000000; another caller's id, an absent id and a same-name caller of the other face answer alike; a retry of `maos.run_task` with the same key after a kill returns the same task id and word. A cross-wire test compares the A2A word with the MCP class for every table row. Planted reds: an update reaches the halt resolver; cancel returns an error or changes the status; a stranger reads a task; `tasks/list` exists; an elicitation sent to a client that did not declare it; `ttlMs: null`; a code in -32000..-32099 allocated; a settled word recomputed.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#10-seam-m2-mcp-tasks
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#11-seam-r1-an-outside-retry-across-a-restart
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (wire.mcp, retry)
- spec — https://github.com/modelcontextprotocol/ext-tasks/blob/cc9aaac1047a9440b07486e38f37060bbebeef4c/specification/2026-07-28/tasks.md (lines 136, 158, 342-410, 511, 835-837; read 2026-12-25)
- spec — https://github.com/modelcontextprotocol/modelcontextprotocol/blob/5f5440bb26a62e2cf3440b92da5a667efa03b267/docs/specification/2026-07-28/basic/patterns/mrtr.mdx (line 246; read 2026-12-25)

## Notes

- Ruled by the operator, 2027-01-01 (R1), as in 39.2: on real Mira the run proves that a caller beside the operator's halt is served and told the truth, and that neither the three answers nor a restart changes its word; `input_required` is proved with a scripted Spirit here and on a real foreign agent in 39.9.
- The cross-wire comparison runs the two production renderers over every frozen word (`crates/maos-bin/tests/cross_wire_39_7.rs`).
- Decided by the operator, 2026-12-25: OD-1 A, OD-2 A. The halt word is proved here, as in 39.2, on Mira; the held foreign run is 39.9. The review's finding 3 is applied: the extension requires the acknowledgement of cancel, forbids `failed` for non-JSON-RPC errors, and 2026-07-28 closes new codes in -32000..-32099.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
