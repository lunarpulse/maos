---
id: 3
type: story
title: "One stop sequence stops a Spirit's whole tree and says effective only when every step confirmed"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-04]
okrs: [OKR-6]
invariants: [INV-5, INV-3, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bin/src/supervision.rs, crates/maos-bin/src/operator_door.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-kernel-core/src/capability/mod.rs, crates/maos-egress/src/proxy.rs, docs/controls/failure-modes.toml]
after: [0, '35.9', '43.6']
refined: false
hitl: false
risk: high
---

# One stop sequence stops a Spirit's whole tree and says effective only when every step confirmed

## Description

Replaces "the token is revoked" as the answer to a stop with one host-side sequence that fences, revokes, cancels, terminates, verifies, settles tasks and records, over every pid, binding and Worker of the Spirit's tree, and reports a verdict an operator can trust. The operator door, a budget denial and a registry quarantine call the same function.

## Requirements

- **E42-REQ-04a — Tree:** WHEN a stop is requested for a Spirit, the sequence shall act on every pid, binding and Worker of that Spirit's tree and not on one token.
- **E42-REQ-04b — Order:** The sequence shall run `fence_gate`, `revoke_authority`, `cancel_inflight`, `terminate_process_tree`, `verify_terminated`, `settle_tasks` and `record` in that order, each with a declared worst case.
- **E42-REQ-04c — Own deadline:** The kill steps shall pass the stop's own deadline to `signal(deadline)` and shall not use `TEARDOWN_BUDGET`.
- **E42-REQ-04d — Revoke all:** `revoke_authority` shall revoke every token of every pid of the tree (`revoke_all_for_pid`).
- **E42-REQ-04e — Verdict:** The sequence shall return `effective` only when steps 1 to 5 confirmed, `incomplete` with the unconfirmed steps named otherwise, and `ambiguous` listing every operation dispatched and not settled.
- **E42-REQ-04f — Door reply:** The door shall reply after `effective`, or at the declared bound as `incomplete`, and shall not reply done on `revoked: true` alone.
- **E42-REQ-04g — Acts first:** The kill steps shall not wait on a log write or on a lock another operation holds, and the request time shall be the door's monotonic time at receipt.
- **E42-REQ-04h — Rows:** The sequence shall write `stop.<id>` rows through the existing log adapter after the actions, naming each step and the verdict.
- **E42-REQ-04i — After effective:** After `effective` the sequence shall evaluate and record the check list of `contract.yaml` section `stop.after_effective_checks`.
- **E42-REQ-04j — Callers:** The door's `revoke-token`, a budget denial at the egress proxy and the registry quarantine shall call the same function, and E38's `stop_foreign_run` shall register as its foreign steps.
- **E42-REQ-04k — Halt fence:** WHERE the Host key `halt_fence_while_pending` is on, a pending halt shall call `fence_gate` only.
- **E42-REQ-04l — Control row:** The story shall add the control row `stop_sequence` (closed) with a planted red.

## Acceptance from the design

- A Worker that traps SIGTERM shall be killed through the pidfd path and the verdict shall be `effective`.
- `settle_tasks` shall end a running or queued task of the target through E43's single terminal rule and never write `completed`; the reason is the one named in `asks/ask-e43-stop-reasons.md`, and until E43 answers the step uses `spirit_unloaded` and says so.
- The proposed step budgets (10, 10, 50, 500 and 200 ms, sum 770 ms) are planning constants that 42.5 replaces by the measured figure.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-3` (same governance for foreign agents), `INV-9` (kernel size)
- Must not change: `crates/maos-kernel-core/src` (reader only); `TEARDOWN_BUDGET` at `crates/maos-kernel-core/src/security/sandbox/t3/child.rs:30`.
- Must not change: the use-time token check and the existing `revoke-token` reply fields (the new fields are added).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-04a, E42-REQ-04d | A Spirit with a second Worker under another token | Both stopped; no active token for any pid | Scenario test |
| E42-REQ-04b, E42-REQ-04c | A Worker that traps SIGTERM | Killed; verdict `effective`; deadline is the stop's own | Scenario test |
| E42-REQ-04e | A step made to fail; an operation dispatched and unsettled | `incomplete` naming the step; `ambiguous` listing the operation | Fault test |
| E42-REQ-04f | The door reply | Carries the verdict and the steps | Door test |
| E42-REQ-04g, E42-REQ-04h | A held log writer during a stop | Kill first, rows after; request time from the door clock | Fault test |
| E42-REQ-04j | A budget denial; a registry quarantine; E38's hook | Each calls the same function | Wiring test |
| E42-REQ-04l | Planted: `verify_terminated` returns confirmed unconditionally | The ignoring-runner case reports `effective` with an arrival after it | Planted red |

Verify: On a test Host start a Worker that traps SIGTERM and a second Worker under another token, run the stop and read the verdict `effective`, the rows and the empty check list; make one step fail and read `incomplete`; apply the planted red and see the sink arrival after the verdict.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#7-seam-s2-the-stop-sequence
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (stop, controls.stop_sequence)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13)

## Notes

- Waits on OD-3 (open) for requirement E42-REQ-04k only.
- Code anchors (main line): the door handler is `crates/maos-bin/src/operator_door.rs:2934-2985`; it stops one binding by token through `crates/maos-bin/src/supervision.rs:2147-2153`; `signal(deadline)` is `:1237-1268`; the hook install is `:2165`; `revoke_all_for_pid` is `crates/maos-kernel-core/src/capability/mod.rs:611`, `set_paused` `:438`; the egress stop is `crates/maos-egress/src/proxy.rs:336-345`; `maosctl stop` today only journals (`crates/maos-cli/src/cli.rs:54-58`).
- E43 answer needed: E43's failure reasons list no stop reason (`/mnt/build/wt/e43/.../arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml:176`); the ask is in `asks/`.
- A wedged Host cannot run this sequence; that boundary is published, not covered.
