---
id: 2
type: story
title: "The A2A face tells an outside caller that a halted task is waiting for the operator, and no caller can answer it"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-03]
okrs: [OKR-3]
invariants: [INV-2, INV-5, INV-6, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-bin/src/a2a_view.rs, crates/maos-bin/src/a2a_listener.rs, crates/maos-bin/src/a2a_authority.rs, crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-a2a-http/src/wire.rs, crates/maos-a2a-http/src/types.rs, crates/maos-bin/tests/a2a_listener_23_5.rs]
after: [1, '43.6', '43.8']
refined: false
hitl: false
risk: high
---

# The A2A face tells an outside caller that a halted task is waiting for the operator, and no caller can answer it

## Description

Today a halted task is served as `TASK_STATE_FAILED` with the text `halted` (`a2a_view.rs:62-72`, `:92`), a blocking call waits for a terminal state only, and nothing says who may answer. This story serves the table of 39.1 on the A2A wire: needs-input for a task held for the operator, a terminal word once the operator decides, the fixed refusals for every reply and cancel, a row for every word served, and no read before recovery has finished.

## Requirements

- **E39-REQ-03a — Words from the table:** `GetTask`, `ListTasks` and `SendMessage` shall serve the word, the fixed status phrase and a `Task.metadata` object under `urn:maos:a2a:ext:needs-operator:v1` (beside E43's `replayUntil`) from `maos-reach`, reading the stored view, the live halt registry and the terminal-row flag; the stored `halt_state` shall not be read.
- **E39-REQ-03b — Blocking ends at interrupted:** A blocking `SendMessage` shall return at an interrupted word and shall re-read every `blocking_recheck_ms` (default 250, at least 50) as well as on `peer_completed`, so an operator's resolution at the door ends a waiting call.
- **E39-REQ-03c — No reply, no cancel:** A message naming a task shall be `UnsupportedOperation` with the fixed text; `CancelTask` shall be `TaskNotCancelable`; neither shall reach a halt resolver or change a task.
- **E39-REQ-03d — Served rows first:** Each distinct word served for a (task, face) shall be logged first as `task.<id>:served` with codes only, by the blocking pool; a failed append shall make the call an error, not a word.
- **E39-REQ-03e — Recovery first:** The listener shall bind only after the store's recovery has given every acknowledged task an outcome.
- **E39-REQ-03f — Filter on the computed word:** `ListTasks` `status` shall filter on the served word over the caller's own tasks.

## Acceptance from the design

- With Mira: a halt raised during a task reads `INPUT_REQUIRED` with kind `halt`, resolver `operator`, `callerInput: not_accepted` and `heldSince`; a blocking send returns at it within `blocking_recheck_ms` plus one poll, not at 60 seconds.
- The operator resolving at the door with `accepted_halt` makes the next read `REJECTED` (`halt_accepted`); with `provided_context` or `authorized_override`, `FAILED` (`halt_released_task_ended`); a waiting call wakes.
- After a restart, a halt on a Spirit outside the standing cast reads `FAILED` (`halt_state_unknown`), never `INPUT_REQUIRED`; a cast member's carried halt still reads `INPUT_REQUIRED`.
- Control rows `reach_halt_join`, `reach_caller_input` (A2A half), `reach_served_row` and `reach_recovery_gate` are added, closed, each with its fault test.

## Invariants & Boundaries

- Binding invariants: `INV-2` (no outside path to an operator verb), `INV-5` (unknown is FAILED), `INV-6` (no word without its row), `INV-11` (codes only in rows).
- Must not change: the A2A consent chain, quotas and message-id dedupe (E43's store scope), the card (39.4 declares the extension), the kernel (ledger 0).
- `a2a_view.rs` is edited by E43's 43.6 first (it removes `Interrupted`); this story starts from that result.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E39-REQ-03a, E39-REQ-03b | Halt during a Mira task; blocking send; poll | `INPUT_REQUIRED` with the metadata; the blocking call returns without waiting out its bound | Journey over TLS |
| E39-REQ-03a | Resolve at the door three ways | `REJECTED` or `FAILED` as the table; a waiting call wakes | Journey |
| E39-REQ-03a | Restart; halt on a non-cast Spirit | `FAILED` `halt_state_unknown` | Journey |
| E39-REQ-03c | Follow-up message; cancel | Fixed texts; nothing changes | Planted red |
| E39-REQ-03d | 50 polls of one word | One served row; none when the append fails and the call errors | Counted rows |
| E39-REQ-03e | Read during recovery | Refused; the face is not bound | Planted red |
| E39-REQ-03a | Read the stored `halt_state`; serve `INPUT_REQUIRED` for an unknown halt; wait 60 s at `INPUT_REQUIRED` | Each fails its named case | Planted reds |

Verify: Run the A2A journey with Mira (halt, three resolutions, restart), count the served rows against polls, then run each planted red and read the failing case; the existing `a2a_listener_23_5` and `a2a_door_glue_23_5` tests pass with their halt expectation edited in this story.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/epic-39-reachable-from-other-substrates.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#5-seam-v2-needs-input-and-who-answers
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (wire.a2a, log_rows, controls)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-9, AD-13)
- spec — https://a2a-protocol.org/latest/specification/ (sections 3.3.3, 3.4.3, 7.6.4; read 2026-12-25)

## Notes

- Open decisions: OD-2 (no reply), OD-4 (approval rows, only when 38.4's hold read exists), OD-5 (row before terminal word), OD-9 (no cancel). The recommended answers are built.
- Code anchors (main tree, HEAD 0ebb5961): `wire_state` `a2a_view.rs:62-72`; `STATUS_HALTED` `:14`; blocking loop `a2a_listener.rs:796-836`; `taskId` refusal `crates/maos-a2a-http/src/wire.rs:341-349`; `cancel_task` `a2a_authority.rs:233`; halt read `directed_task.rs:1138-1143` and `halt_for_task` `:1267-1283`; carry-over `halt_carry.rs:1-12`, called at `main.rs:7416`, listener started at `main.rs:11515`. E43's `Task.metadata` and `replayUntil`: `wt/e43:crates/maos-bin/src/a2a_view.rs:19, 99-101`.
- If 43.8 offers no way to know recovery has finished, the story stops and asks Main.
