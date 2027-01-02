---
id: 2
type: story
title: "The A2A face tells an outside caller that a task is waiting for the operator"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-03]
okrs: [OKR-3]
invariants: [INV-2, INV-5, INV-6, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-bin/src/a2a_view.rs, crates/maos-bin/src/a2a_listener.rs, crates/maos-bin/src/a2a_authority.rs, crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-bin/src/approval_hold.rs, crates/maos-a2a-http/src/wire.rs, crates/maos-a2a-http/src/types.rs, crates/maos-bin/tests/a2a_listener_23_5.rs]
after: [1, '43.6', '43.8']
refined: false
hitl: false
risk: high
---

# The A2A face tells an outside caller that a task is waiting for the operator

## Description

Rewire `a2a_view` to the table: read the stored view, the durable halt decision first and the registry for pending only, the Spirit's pending halt or approval hold, and the settled word, through small probe traits implemented in `maos-bin`; serve the word, the fixed phrase and, only when the request's `A2A-Extensions` header names `urn:maos:a2a:ext:needs-operator:v1`, the metadata object beside E43's `replayUntil`. A blocking `SendMessage` returns at an interrupted word and at a SUBMITTED task blocked by a held Spirit, and re-reads every `blocking_recheck_ms` as well as on `peer_completed`. A follow-up message naming a task answers `UnsupportedOperation` with the fixed text; `CancelTask` stays `TaskNotCancelable`; `ListTasks` filters on the computed word. The first terminal word is settled in the store before it is served and a failed settle is an error. The faces bind only after E43's pass 1 and the halt carry-over (a test of that order). Add the control rows `reach_word_settled`, `reach_halt_decision_first` and `reach_caller_input` (A2A half). No row is written per word.

## Requirements

- **E39-REQ-03a — Words from the table:** `GetTask`, `ListTasks` and `SendMessage` shall serve the word and fixed phrase from `maos-reach`; the needs-operator metadata shall be served only when the request's `A2A-Extensions` header names the extension URI.
- **E39-REQ-03b — Blocking ends early:** A blocking send shall return at an interrupted word and at a SUBMITTED task blocked by a held Spirit, re-reading every `blocking_recheck_ms` and on `peer_completed`.
- **E39-REQ-03c — No reply, no cancel:** A message naming a task shall be `UnsupportedOperation` with the fixed text and `CancelTask` shall be `TaskNotCancelable`; neither shall reach a halt resolver.
- **E39-REQ-03d — Settle before serve:** The first terminal word shall be settled in E43's `task_outside_word` before it is served; a failed settle shall be an error.
- **E39-REQ-03e — Order:** The listener shall bind only when `recovery_state()` is `BootComplete`, which the root sets after the halt carry-over; a test shall assert that no earlier state binds.
- **E39-REQ-03f — No per-word rows:** The face shall write no row per word or per poll.

## Acceptance from the design

- On a real Host with Mira: a caller beside the halt of the operator's own task is served and told the truth; the three answers and a restart do not change its word (ruled by the operator, 2027-01-01).
- With a scripted Spirit: a halt reads `INPUT_REQUIRED` with kind, resolver `operator`, `callerInput: not_accepted` and `heldSince`; a task that waits behind a held Spirit reads `SUBMITTED` with `blockedBy`.
- The operator's three resolutions give FAILED `halt_accepted` or FAILED `halt_released_task_ended`, and the word never changes afterwards.
- Control rows `reach_word_settled`, `reach_halt_decision_first` and `reach_caller_input` (A2A half) are added.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-5`, `INV-6`, `INV-11`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

On a real Host with Mira, over A2A: while the halt of the operator's own task is pending, another caller's task is served and told the truth (SUBMITTED or WORKING, then COMPLETED, never a hold); the operator's three answers at the door do not change that caller's word, nor does a restart with a pending halt, which is carried over. Over a real A2A call with a scripted Spirit: a halt during a task reads INPUT_REQUIRED (kind halt, resolver operator, callerInput not_accepted, heldSince) and a blocking send returns within `blocking_recheck_ms` plus one poll; a task that waits behind a held Spirit reads SUBMITTED with blockedBy and its blocking send returns; a resolution makes the next read FAILED halt_accepted or FAILED halt_released_task_ended; the word then never changes: after a Spirit stop that drains the halt, after a restart that carries it back, and after a second read. A task read before pass 1 finishes is impossible (the face is not bound). A follow-up message and a cancel are refused with the fixed texts and change nothing. The metadata object is absent without the activation header. Planted reds: read the registry before the durable decision; recompute a settled word; serve when the settle write fails; wait 60 s at INPUT_REQUIRED; bind before the carry-over; let a follow-up reach `ResolveHalt`; serve the metadata without activation. Existing A2A tests pass with the halt expectation edited in the same story.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#5-seam-v2-needs-input-and-who-answers
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (wire.a2a, vocabulary, controls)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-9, AD-13)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/docs/specification.md (lines 446, 565, 617, 998-1110; read 2026-12-25)

## Notes

- Ruled by the operator, 2027-01-01 (R1): a pending halt is told as a hold only where the task really waits, by the dispatcher's own condition; what runs does not change. Reason: the halt of one task does not stop Mira's queue, so a caller beside it was told a hold that was not there, and its task ended 40 ms later. A caller's task never halts Mira (ADR-073, kept), so the real run proves the caller beside the operator's halt; `INPUT_REQUIRED` and `blockedBy` keep their component tests here. `blockedBy` on real Mira is proved in 42.4, whose dispatcher holds the queue during a halt, and a caller's own held task in 39.9. A blocking send returns as soon as it reads a hold, so no call waits there for a resolution to wake it.
- Proof: `crates/maos-journey-test/tests/reach_39.rs::a_caller_beside_the_operators_halt_is_served_and_told_the_truth` (both faces) and `crates/maos-bin/tests/a2a_listener_23_5.rs::a_halt_is_told_only_where_the_task_waits`.
- Decided by the operator, 2026-12-25: OD-2 A. `a2a_view.rs` is edited by E43's 43.6 first (it removes `Interrupted`); this story starts from that result. The halt word is proved here on Mira, the only halt producer; a foreign agent's wait is the approval hold. If an E43 ask is not built, the story stops and asks Main. The card's declaration of the extension is 39.4's.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
