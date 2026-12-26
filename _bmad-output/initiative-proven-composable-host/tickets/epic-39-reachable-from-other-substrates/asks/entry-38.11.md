> **Taken by E38 (entry 38.11 exists in its `tickets.toml`), 2026-12-25.** The text below is kept as the ask.

# Entry for Epic 38 (for SofiaE38-2): 38.11, a foreign agent as a directed-task target

Moved from E39's v1.0.0 story 39.7 on the review's finding (it lives in E38's files, needs no E39 face, the door needs it to task a foreign agent too, and E38 has not started). E39 stories 39.8 and 39.9 depend on it (`after = ["38.11"]`). Written as a ready `tickets.toml` entry; ids and `after` follow E38's integer ids.

```toml
[[entry]]
id = 11
type = "story"
title = "A directed task reaches a foreign agent as one ACP session and ends by a closed table of stop reasons"
description = "Register a `TaskRunner` (`crates/maos-bin/src/directed_task.rs`, trait at :213, `DirectedTasks::register`) per foreign Spirit over 38.6's ACP client so the Spirit is directable (`is_directable`, :547) and an alias for it boots on the A2A listener (`a2a_listener.rs:311-316`) and the door. One task is one fresh ACP session (`session/new`, `cwd = /tmp`, no MCP servers: D7). The prompt is the task text; the task id and the attempt id are passed to the run so every operation row (decided, dispatched, settled) carries them (a `DirectedTaskDelivery {task_id, attempt_id}` as 43.7 does for frames). `end_turn` completes with the answer through the existing redaction before the store; every other outcome maps to an existing reason word only (the store writes no others): refusal -> inference_refused; max_tokens and max_turn_requests -> no_answer; cancelled, a stop by the Host, an agent or shim exit -> session_ended; the turn budget (`port.turn_budget()`, installed_spirits.rs:517) -> deadline_exceeded; an unknown stop reason -> no_answer, never completed. Agent text reaches the artifact only. A pending approval hold or a native halt keeps the task `running` (38.4's hold waits and decides again). Expose a read of pending holds keyed by Spirit and time (the existing `ApprovalHold::pending`, approval_hold.rs:114, is not keyed by Spirit), and make the foreign Spirit's pid and id resolve in the halt registry (`halt_metadata_for_spirit`)."
verify = "Against the frozen corpus's deterministic backend and a recorded ACP transcript of the real agent (no paid call): each stop reason of the corpus ends in its row; an answer containing a state word (for example INPUT_REQUIRED) changes nothing but the artifact; a held operation keeps the task running and, approved, the same task completes; a native halt raised on the run is visible by Spirit; the turn deadline ends deadline_exceeded; two tasks never share a session; the alias boots; operation rows of a run carry the task id and attempt id. Planted reds: treat an unknown stop reason as completed; copy agent text into a status; reuse a session across tasks; complete without the redaction; register no runner while marking the Spirit directable; drop the task id from an operation row."
covers = ["R4"]
okrs = ["OKR-3"]
invariants = ["INV-2", "INV-3", "INV-5", "INV-11"]
after = [4, 6]
hitl = false
risk = "high"
refine = true
```

## Contract needs (for E38's contract.yaml)

- `foreign_runner`: the stop-reason table above, `session: one per task`, `agent_text: artifact only`, `deadline: the existing turn budget (suitability for Docker Agent unconfirmed)`.
- `operation_rows`: each carries `task_id` and `attempt_id`; E39's join check J7 fails on an operation row without them, on a completed task lacking decided, dispatched and settled rows for an expected effect, and on a refused effect with a dispatched row.
- `holds_read`: pending approval holds readable by Spirit and time; E39 serves INPUT_REQUIRED (A2A) or `input_required` (MCP) for a running foreign task while one is pending, and a queued task behind that Spirit reads SUBMITTED with `blockedBy`.
- `halt_identity`: the foreign Spirit's pid and id in the registry; whether it belongs to the standing cast for halt carry-over (`halt_carry.rs:38-60`) is unconfirmed and E39's 39.9 observes it.
- Parent change: E38's `okr` note ("E39 owns outside calling") stays true: E38 builds the runner, E39 the faces.
