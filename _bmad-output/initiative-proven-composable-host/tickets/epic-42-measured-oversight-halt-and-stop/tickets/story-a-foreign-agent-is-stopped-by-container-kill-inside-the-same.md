---
id: 6
type: story
title: "A foreign agent is stopped by container kill inside the same bound and the same harness"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-07]
okrs: [OKR-6, OKR-3]
invariants: [INV-3, INV-5]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, crates/maos-bin/src/stop_sequence.rs, crates/maos-bench]
after: [5]
refined: false
hitl: true
risk: high
---

# A foreign agent is stopped by container kill inside the same bound and the same harness

## Description

Composes E38's foreign-agent hooks into the one stop sequence and measures the real pinned agent in its container with the same harness, so that a foreign agent has no exempt path. SIGTERM and `session/cancel` are sent but never relied on.

## Requirements

- **E42-REQ-07a — One function:** The sequence shall call E38's hooks `fence_gate`, `revoke_run_authority`, `cancel_inflight`, `terminate_process_tree` and `verify_terminated` as its foreign steps, and `stop_foreign_run` shall not run on its own.
- **E42-REQ-07b — Container kill:** The sequence shall stop a hosted foreign agent by container custody kill and shall not rely on SIGTERM or `session/cancel` for the bound.
- **E42-REQ-07c — Holds first:** WHEN a stop arrives, the sequence shall invalidate every undispatched hold of the turn before it acknowledges the stop.
- **E42-REQ-07d — Cancel is not death:** WHERE `session/cancel` is sent, the sequence shall treat a `cancelled` stop reason as proof of neither a halt nor a dead process and shall still kill the container.
- **E42-REQ-07e — Ambiguous:** An operation dispatched and not settled at stop time shall be recorded `ambiguous` and never reported as retracted.
- **E42-REQ-07f — Harness class:** The harness shall include the real pinned agent with its scripted backend at both loads, 299 stops each, and the same leak rule.

## Acceptance from the design

- With the real agent, a revocation during a turn shall end the effect stream within the declared bound.
- A stop delivered only as `session/cancel` shall be shown to leave the process alive, and the sequence shall kill it anyway.
- The hook names and their contract are E38's (`contract.yaml` of E38, `foreign_stop_hooks`); this story adds the registration and the measurement, and the bound stays E42's.

## Invariants & Boundaries

- Binding invariants: `INV-3` (same governance for foreign agents), `INV-5` (closed on undecidable)
- Must not change: E38's frame path and its hold semantics; the agent image and its lock.
- Must not change: the harness rules of 42.5.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-07a, E42-REQ-07b | A revocation during a turn of the real agent | The effect stream ends within the declared bound | Harness class |
| E42-REQ-07d | Only `session/cancel` sent | The process stays alive; the sequence kills it | Scenario test |
| E42-REQ-07c | A pending hold at stop time | Invalidated before the acknowledgement; a late approval is refused | Scenario test |
| E42-REQ-07e | An operation dispatched and unsettled | `foreign.<run>.op.<seq>:ambiguous` | Scenario test |
| E42-REQ-07f | 299 stops per load | P99, maximum and leaks published | Harness run |
| Planted red | The container kill step removed | The agent outlasts the bound | Planted red |

Verify: With the pinned agent in its container run the foreign-agent class at both loads (P99, maximum and zero leaks on the page), send only `session/cancel` and see the process survive and then be killed by the sequence, and remove the kill step to see the bound missed.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#6-seam-s1-what-a-stop-is-and-what-is-in-flight
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (foreign_stop_hooks, acp stop and cancel)

## Notes

- Needs E38's 38.9 (provide the foreign-run hooks the shared stop sequence calls). Epic 42's `after` list in `tickets/tickets.toml` names epics 35, 43 and 39 only, and the ticket-tree check refuses an `after` id of an epic the epic does not declare (tested 2026-12-25: `undeclared-after`), so the id is written here and not in `after`; the final report asks for the direct epic edge to 38.
- Evidence: Docker Agent's SIGINT/SIGTERM cancel the context and the shutdown is "a final join that an uncooperative runtime or tool can delay"; `session/cancel` is a notification with no reply (E38 `contract.yaml:37`), so container custody kill is the stop.
- The agent runs against a scripted local backend; no paid call.
