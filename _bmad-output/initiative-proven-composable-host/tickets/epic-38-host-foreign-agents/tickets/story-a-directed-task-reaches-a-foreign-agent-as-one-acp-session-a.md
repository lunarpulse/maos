---
id: 11
type: story
title: "A directed task reaches a foreign agent as one ACP session and ends by a closed table of stop reasons"
parent: epic-38-host-foreign-agents
covers: [R11]
okrs: [OKR-3]
invariants: [INV-2, INV-3, INV-5, INV-11]
context: [crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/a2a_listener.rs, crates/maos-bin/src/approval_hold.rs, crates/maos-domain/src/approval_hold.rs, crates/maos-kernel-core/src/halt/mod.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-bin/src/installed_spirits.rs]
after: [4, 5, 6, 9]
refined: false
hitl: false
risk: high
---

# A directed task reaches a foreign agent as one ACP session and ends by a closed table of stop reasons

## Description

Moved from E39's v1.0.0 story 39.7 (ask: epic-39 asks/entry-38.11.md). Register a `TaskRunner` (`crates/maos-bin/src/directed_task.rs`, trait at :213, `DirectedTasks::register` :518) per foreign Spirit over 38.6's ACP client so the Spirit is directable (`is_directable` :547) and an alias for it boots on the A2A listener (`a2a_listener.rs:311-316`) and the door. One task is one fresh ACP session in the Spirit's run (`session/new`, `cwd = /tmp`, no MCP servers; the session is closed with `session/close`, which the real agent advertises, when the task ends). Tasks of one Spirit are serialised by its pump (one task at a time), so a task's prompt is the only prompt in flight and never preempts another turn; 38.6's one-prompt-at-a-time rule and the real agent's `a new session/prompt cancels the running turn` therefore never meet. The prompt is the task text; the attempt id and the task id (from E43's `AttemptContext`, `crates/maos-bin/src/task_attempt.rs:85-97` in the E43 tree) are passed to the run so every operation row (decided, dispatched, settled, refused, ambiguous) of that session carries `task_id` and `attempt_id`. `end_turn` completes with the answer through the existing redaction before the store. Every other outcome maps to a word of E43's closed list of 22 failure reasons (E43 contract `failure_reasons`; the store writes no others): `refusal` -> `inference_refused`; `max_tokens` and `max_turn_requests` -> `no_answer`; `cancelled`, a stop by the Host, an agent exit or a shim exit -> `session_ended`; the turn budget -> `deadline_exceeded` (it wins over the `cancelled` its own cancel produces); an unknown stop reason -> `no_answer`, never completed; a JSON-RPC error on the prompt (the real agent reports fatal runtime failures as -32603 with a runtime code, docs/features/acp/index.md:167) -> `no_answer` with the code dropped. Agent text reaches the artifact only. A pending approval hold or a native halt keeps the task `running` (38.4 waits and decides again). Expose a read of pending holds keyed by Spirit and by deadline: `ApprovalHold::pending` (`approval_hold.rs:114`) is unkeyed but each `PendingApproval` carries `target = spirit:<id>` and a deadline (`maos-domain approval_hold.rs:108-121`), so the read filters on it. Give the foreign Spirit a pid and an id in the halt registry (`halt_metadata_for_spirit`, `halt/mod.rs:417`; the run's lease is already spawned with a pid, `worker_spawn.rs:1673-1686`). The runner declares class `foreign.<spirit>` with effect `unknown`, so the E43 gate never re-runs a foreign task; `is_known_class` must accept that prefix, which is a written ask for E43 (`asks/ask-e43-foreign-class.md`), not an edit made here. Adds the row `foreign_task_runner`.

## Requirements

- **R11.01 — register runner:** WHEN the Host sets up a foreign Spirit, the Host shall register one `TaskRunner` for that Spirit over the 38.6 ACP client.
- **R11.02 — directable:** WHEN a runner is registered for a foreign Spirit, the Host shall report that Spirit as directable.
- **R11.03 — listener alias:** WHEN an `expose` alias names a directable foreign Spirit, the A2A listener shall boot that alias.
- **R11.04 — door alias:** WHEN an `expose` alias names a directable foreign Spirit, the door shall boot that alias.
- **R11.05 — no false directability:** IF a foreign Spirit has no registered runner, THEN the Host shall report that Spirit as not directable.
- **R11.06 — alias refusal:** IF an alias names a Spirit without a runner, THEN the Host shall refuse at boot with `its Spirit is not directable on this Host`.
- **R11.07 — story row:** WHEN this story is delivered, the implementer shall add the row `foreign_task_runner`.
- **R11.08 — fresh session:** WHEN a task starts, the runner shall open a new ACP session in the Spirit's run with `session/new`.
- **R11.09 — session directory:** WHEN opening a task session, the runner shall set `cwd` to `/tmp`.
- **R11.10 — no MCP:** WHEN opening a task session, the runner shall pass no MCP servers.
- **R11.11 — session ordinal:** WHEN a task session starts, the runner shall record a distinct session ordinal in its `acp.session_started` row.
- **R11.12 — prompt text:** WHEN a task session is open, the runner shall send the task text as the prompt.
- **R11.13 — session close:** WHEN a task ends, the runner shall close that task's session with `session/close`.
- **R11.14 — serial tasks:** WHILE a task is in progress, the Spirit's pump shall hold every later task of that Spirit.
- **R11.15 — session order:** WHEN starting a later task, the runner shall open its session only after the earlier session has closed.
- **R11.16 — single prompt:** WHILE a prompt is outstanding, the runner shall send no other prompt for that Spirit.
- **R11.17 — completion:** WHEN the agent stops with `end_turn`, the runner shall end the task `completed` with the answer.
- **R11.17a — only `end_turn` completes:** IF the agent stops with anything but `end_turn`, THEN the runner shall never end the task `completed`.
- **R11.18 — redaction:** WHEN completing a task, the runner shall apply the existing redaction to the answer before the store receives it.
- **R11.19 — refusal:** IF the agent stops with `refusal`, THEN the runner shall end the task with `inference_refused`.
- **R11.20 — token limit:** IF the agent stops with `max_tokens`, THEN the runner shall end the task with `no_answer`.
- **R11.21 — request limit:** IF the agent stops with `max_turn_requests`, THEN the runner shall end the task with `no_answer`.
- **R11.22 — cancelled:** IF the agent stops with `cancelled` before the turn budget elapses, THEN the runner shall end the task with `session_ended`.
- **R11.23 — Host stop:** IF the Host stops the task, THEN the runner shall end the task with `session_ended`.
- **R11.24 — agent exit:** IF the agent exits during a task, THEN the runner shall end the task with `session_ended`.
- **R11.25 — shim exit:** IF the shim exits during a task, THEN the runner shall end the task with `session_ended`.
- **R11.26 — unknown stop:** IF the agent returns an unknown stop reason, THEN the runner shall end the task with `no_answer`.
- **R11.27 — prompt error:** IF the prompt returns a JSON-RPC error, THEN the runner shall end the task with `no_answer`.
- **R11.28 — error code:** IF the prompt returns a JSON-RPC error, THEN the runner shall drop the error code.
- **R11.29 — closed reasons:** The runner shall write only failure reasons from E43's closed `failure_reasons` list.
- **R11.30 — budget cancel:** WHEN the turn budget elapses, the runner shall send `session/cancel`.
- **R11.31 — budget precedence:** IF the turn budget has elapsed, THEN the runner shall end the task with `deadline_exceeded`, despite a resulting `cancelled`.
- **R11.32 — artifact only:** WHEN the agent returns answer text, the runner shall place that text only in the sealed artifact.
- **R11.33 — state words:** IF an answer contains `INPUT_REQUIRED`, `FAILED` or `COMPLETED`, THEN the runner shall leave task state unaffected by that text.
- **R11.34 — held operation:** WHILE an approval hold is pending, the runner shall keep the task `running`.
- **R11.35 — hold read:** WHEN a caller reads pending holds for a Spirit, the Host shall return only holds targeting that Spirit.
- **R11.36 — hold deadline:** WHEN returning a pending hold, the Host shall include the hold's deadline.
- **R11.37 — approval resumes:** WHEN a held operation is approved, the runner shall continue the task under the same task id.
- **R11.38 — hold expiry:** IF a hold expires without approval, THEN the Host shall refuse the held operation.
- **R11.39 — end after expiry:** IF a held operation is refused on expiry, THEN the runner shall end the task by the agent's own stop reason.
- **R11.40 — halt pid:** WHEN a foreign Spirit's run is spawned, the Host shall register the run's pid for that Spirit in the halt registry.
- **R11.41 — halt id:** WHEN registering a foreign Spirit for halts, the Host shall give that Spirit an id in the halt registry.
- **R11.42 — halt visibility:** WHEN a native halt is raised for the Spirit's pid, `halt_metadata_for_spirit` shall return that halt.
- **R11.43 — halted task:** WHILE a native halt is unresolved, the runner shall keep the task `running`.
- **R11.44 — task id rows:** WHEN a task session writes a decided, dispatched, settled, refused or ambiguous row, the run shall record `task_id`.
- **R11.45 — attempt id rows:** WHEN a task session writes a decided, dispatched, settled, refused or ambiguous row, the run shall record `attempt_id`.
- **R11.46 — new attempt:** WHEN a task is attempted again, the attempt context shall supply a new attempt id.
- **R11.47 — stable task:** WHEN a task is attempted again, the attempt context shall keep the same task id.
- **R11.48 — task class:** The runner shall declare the class `foreign.<spirit>` for its tasks.
- **R11.49 — unknown effect:** The runner shall declare effect `unknown` for the foreign class.
- **R11.50 — rerun refusal:** IF `may_rerun` is asked about a foreign class, THEN the E43 gate shall refuse with the unknown-effect refusal.
- **R11.51 — recovery failure:** IF recovery finds an interrupted foreign task, THEN the recovery path shall fail that task with a typed failure.
- **R11.52 — no redispatch:** IF recovery finds an interrupted foreign task, THEN the recovery path shall leave it undispatched.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-5`, `INV-11` (short handles not stated in the entry).
- Must not change: E43's closed list of 22 failure reasons; the store writes no others.
- Must not change: 38.6's one-prompt-at-a-time rule.
- Must not change: the existing redaction applied before the store.
- Must not change: the approval hold store; the pending-hold read filters on the target that each `PendingApproval` already carries.
- Must not change: E43's `is_known_class` is not edited here; accepting the `foreign.` prefix is a written ask (`asks/ask-e43-foreign-class.md`).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| V1 Directability (R11.01–R11.07) | Foreign Spirit with a runner, then without one; `expose` alias | With runner: directable, alias boots on A2A listener and door. Without: boot refuses with `its Spirit is not directable on this Host`. Row `foreign_task_runner` exists. | Boot test in both configurations |
| V2 Session lifecycle (R11.08–R11.16) | Two tasks submitted to one foreign Spirit | Two distinct session ordinals; second opens after first closes; one prompt outstanding at most; `cwd` is `/tmp`; no MCP servers | Recorded ACP transcript, `acp.session_started` rows |
| V3 Stop reasons (R11.17–R11.29, R11.17a) | `end_turn`, `refusal`, `max_tokens`, `max_turn_requests`, `cancelled`, Host stop, agent exit, shim exit, unknown string, prompt error | `completed` (redacted), `inference_refused`, `no_answer`, `no_answer`, `session_ended`, `session_ended`, `session_ended`, `session_ended`, `no_answer`, `no_answer` (code dropped) respectively | Frozen corpus on deterministic backend, stored task rows |
| V4 Turn budget (R11.30–R11.31) | Turn budget elapses; agent answers `cancelled` | `session/cancel` sent; task ends `deadline_exceeded` | Transcript, task row |
| V5 Agent text (R11.32–R11.33) | Answer contains `INPUT_REQUIRED`, `FAILED` or `COMPLETED` | Task state unaffected; text appears only in the sealed, redacted artifact | Compare status, reason, artifact |
| V6 Approval hold (R11.34–R11.39) | Held operation, then approval; separately, expiry | Task stays `running`; hold listed for the Spirit with deadline; approval completes same task id; expiry refuses the operation, agent's stop reason ends task | Pending-hold read, task row, operation rows |
| V7 Native halt (R11.40–R11.43) | Native halt raised for the foreign Spirit's pid | Halt returned by Spirit; task stays `running` until resolved | `halt_metadata_for_spirit` read, task row |
| V8 Attribution (R11.44–R11.47) | All five operation row kinds; second attempt of one task | Every row carries `task_id`, `attempt_id`; second attempt has new attempt id, same task id | Operation row inspection, E39 join check J7 |
| V9 Recovery (R11.48–R11.52) | Interrupted foreign task recovered; `may_rerun` on foreign class | Unknown-effect refusal; typed failure; no re-dispatch | Recovery gate test |
| N1 Stop-reason table (R11.26) | Plant: map an unknown stop string to `completed` | Check goes red | Stop-reason corpus case |
| N2 Agent text (R11.32–R11.33) | Plant: copy an answer into a status or reason | Check goes red | State-word answer case |
| N3 Session reuse (R11.08, R11.15) | Plant: send a second task on the first task's session | Check goes red | Two-task session ordinal check |
| N4 Redaction (R11.18) | Plant: complete without the redaction | Check goes red | Sealed artifact check |
| N5 Directability (R11.05–R11.06) | Plant: mark the Spirit directable with no runner registered | Check goes red | No-runner boot test |
| N6 Operation rows (R11.44) | Plant: drop the task id from one row kind | E39's join check J7 fails | Join check J7 |
| N7 Re-run (R11.49–R11.50) | Plant: declare the foreign class `side_effect_free` | Recovery gate test goes red | Recovery gate test |
| N8 Deadline (R11.31) | Plant: let the cancel's `cancelled` win over the budget | Check goes red | Turn-budget case |

Verify: Against the frozen corpus's deterministic backend and a recorded ACP transcript of the real agent (no paid call): each stop reason of the corpus ends in its row; an answer containing a state word (for example INPUT_REQUIRED) changes nothing but the artifact; a held operation keeps the task running and, approved, the same task completes; a native halt raised on the run is visible by Spirit; the turn deadline ends deadline_exceeded; two tasks never share a session and never overlap; the alias boots; operation rows of a run carry the task id and attempt id; a foreign task is never re-run by recovery. Planted reds: treat an unknown stop reason as completed; copy agent text into a status; reuse a session across tasks; complete without the redaction; register no runner while marking the Spirit directable; drop the task id from an operation row; declare the foreign class re-runnable.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- ask — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/asks/entry-38.11.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (foreign_runner, operation_rows, holds_read, halt_identity)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D13)

## Notes

- Needs checked against E38's own stories: one session per task meets 38.6's one-prompt-at-a-time rule because tasks of a Spirit are serialised; the hold read needs no store change because `PendingApproval` already names the Spirit; the closed stop-reason table needed one added row (prompt error) and the real agent's budget error has no MAOS meaning; E43's operation-row side is task_attempt.rs, whose class list must learn `foreign.<spirit>`; E38's `okr` note stands: E38 builds the runner, E39 the faces.
- Unconfirmed: a second `session/new` after `session/close` in one real-agent process works; the real agent's turn deadline suits the existing turn budget.
