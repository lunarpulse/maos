---
id: 7
type: story
title: "A foreign agent is stopped by container kill inside the same bound and the same harness"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-07]
okrs: [OKR-6, OKR-3]
invariants: [INV-3, INV-5]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, crates/maos-bin/src/stop_sequence.rs, crates/maos-bench]
after: [6, '38.9']
refined: true
hitl: true
risk: high
---

# A foreign agent is stopped by container kill inside the same bound and the same harness

## Description

Composes E38's foreign-agent hooks into the one stop sequence and measures the real pinned agent in its container with the same harness, so a foreign agent has no exempt path. SIGTERM and `session/cancel` are sent but never relied on.

## Requirements

- **E42-REQ-07a — One function:** The sequence shall call E38's hooks `fence_gate`, `revoke_run_authority`, `cancel_inflight`, `terminate_process_tree` and `verify_terminated` as its foreign steps, and `stop_foreign_run` shall not run beside it; the story shall build no second path.
- **E42-REQ-07b — Container kill:** The sequence shall stop a hosted foreign agent by container custody kill and shall not rely on SIGTERM or `session/cancel` for the bound.
- **E42-REQ-07c — Holds first:** WHEN a stop arrives, the sequence shall invalidate every undispatched hold of the turn before it acknowledges the stop.
- **E42-REQ-07d — Cancel is not death:** WHERE `session/cancel` is sent, the sequence shall treat a `cancelled` stop reason as proof of neither a halt nor a dead process and shall still kill the container.
- **E42-REQ-07e — Ambiguous:** An operation dispatched and not settled at stop time shall be recorded `ambiguous` and never reported as retracted.
- **E42-REQ-07f — Harness class:** The harness shall include the real pinned agent with its scripted backend, with unmediated effects from its container, at both loads and each trigger, 299 stops per cell, with the same leak and survivor rules.

## Acceptance from the design

- A stop delivered only as `session/cancel` shall be shown to leave the process alive, and the sequence shall kill it anyway.
- The hook names and contract are E38's (`foreign_stop_hooks`); this story adds the registration and the measurement; the bound stays E42's.

## Invariants & Boundaries

- Binding invariants: `INV-3` (same governance for foreign agents), `INV-5` (closed on undecidable)
- Must not change: E38's frame path, hold semantics, the agent image and its lock; the harness rules of 42.6.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-07a, E42-REQ-07b, E42-REQ-07f | A stop during a turn of the real agent | The effect stream ends within the declared bound; no survivor | Harness class |
| E42-REQ-07d | Only `session/cancel` sent | The process stays alive; the sequence kills it | Scenario test |
| E42-REQ-07c | A pending hold at stop time | Invalidated before the acknowledgement; a late approval is refused | Scenario test |
| E42-REQ-07e | An operation dispatched and unsettled | `foreign.<run>.op.<seq>:ambiguous` | Scenario test |
| Planted red | The container kill step removed | The agent outlasts the bound | Planted red |

Verify: With the pinned agent in its container run the foreign-agent class at both loads (P99, maximum, zero leaks and survivors on the page), send only `session/cancel` and see the process survive and then be killed, and remove the kill step to see the bound missed.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#6-seam-s1-what-a-stop-is-and-what-is-in-flight
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (foreign_stop_hooks)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- The hooks exist on the main line (`crates/maos-bin/src/foreign/stop.rs:88-184`, 6c84279b); their review fixes are on `pch/e38-review-fixes`. Which caller of `stop_foreign_run` then goes through the sequence is settled in 42.4 (E42-REQ-04v).
- Needs E38's 38.9 (provide the foreign-run hooks the shared stop sequence calls); the edge to epic 38 is declared in `tickets/tickets.toml`. Kept apart from 42.6 because it needs the real agent and 38.9.
- Evidence: Docker Agent's SIGINT and SIGTERM cancel the context and the shutdown is "a final join that an uncooperative runtime or tool can delay"; `session/cancel` is a notification with no reply (E38 `contract.yaml:37`), so container custody kill is the stop.
- The agent runs against a scripted local backend; no paid call.
