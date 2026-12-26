---
id: 4
type: story
title: "One stop sequence writes its intent first, kills the whole tree and says effective only when the tree and the tasks are confirmed"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-04]
okrs: [OKR-6]
invariants: [INV-5, INV-3, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bin/src/supervision.rs, crates/maos-bin/src/operator_door.rs, crates/maos-bin/src/quarantine.rs, crates/maos-bin/src/admission.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-bin/src/directed_task.rs, crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs, crates/maos-kernel-core/src/capability/mod.rs, crates/maos-cli/src/cli.rs, docs/controls/failure-modes.toml]
after: [0, 2, '35.9', '43.6']
refined: false
hitl: false
risk: high
---

# One stop sequence writes its intent first, kills the whole tree and says effective only when the tree and the tasks are confirmed

## Description

Replaces "the token is revoked" as the answer to a stop with one host-side sequence that writes a durable intent, fences, revokes, cancels, kills the Spirit's whole tree, verifies it, settles the tasks and records, and reports a verdict an operator can trust. The intent is the existing durable quarantine hold, so a stop survives a Host restart. An offline stop kills the recorded survivors of a dead or wedged Host.

## Requirements

- **E42-REQ-04a — Intent first:** WHEN a stop is requested for a Spirit, the sequence shall write the quarantine hold with cause `stop` (temp file, fsync, rename, directory fsync) before any other action.
- **E42-REQ-04b — Durable or incomplete:** IF the hold write fails, THEN the fence shall still apply and the verdict shall be `incomplete: intent_not_durable`.
- **E42-REQ-04c — Whole tree:** The sequence shall act on every pid, binding, Worker and stdio server of the Spirit's tree and not on one token.
- **E42-REQ-04d — Tree kill:** The sequence shall kill a T3 Worker by container runtime kill, a Worker with a cgroup by `cgroup.kill`, and any other by killing the process group it leads before its leader is reaped, with the stop's own deadline and never `TEARDOWN_BUDGET`.
- **E42-REQ-04e — Group leader:** The Worker child shall be spawned as a process-group leader through the one edit in `base_command`, which shall carry its AD-1 ledger entry and be offset in the same story.
- **E42-REQ-04f — Verify tree:** The sequence shall confirm the tree gone by empty cgroup, empty group (`kill(-pgid, 0)` giving ESRCH) or container inspect, and name any residue.
- **E42-REQ-04g — No tree primitive:** WHERE the host has no pidfd or the tier has no tree primitive, the verdict shall be `incomplete` with `tree_kill_unavailable`, never `effective`.
- **E42-REQ-04h — Settle tasks:** The sequence shall end the target's running and queued tasks `failed` through E43's terminal rule with a stop reason, and this step shall be part of `effective`.
- **E42-REQ-04i — Verdict:** The sequence shall return `effective` only with the hold durable, the tree confirmed gone, the tasks settled and the after-stop list empty; otherwise `incomplete` naming the steps; and shall list unsettled operations as `ambiguous` and print calls in flight and `spend_after_stop`.
- **E42-REQ-04j — Restart:** WHEN the Host restarts after a stop, the hold shall be re-applied at the Spirit's admission and its queued task shall end `spirit_quarantined` or the stop reason, until the operator runs `quarantine-release`.
- **E42-REQ-04k — Mid-stop death:** IF the Host dies between `intent` and `record`, THEN the restart shall record the stop as `recovered`.
- **E42-REQ-04l — Acts first:** The kill steps shall not wait on the log writer or on a lock another operation holds, and `record` shall wait for the writer within a stated bound or print `record_pending`.
- **E42-REQ-04m — Fence set:** A Host-side fence reason set (`quarantine_hold`, `stopped`, `halt_pending`) shall be the only writer of `set_quarantined`, and a director's resume or a `quarantine-release` shall not lift another reason.
- **E42-REQ-04n — Callers:** `maosctl stop` for a Spirit, `revoke-token` for one binding (no hold), a budget denial at the egress proxy and the registry quarantine shall call the same function.
- **E42-REQ-04o — Offline:** Workers and stdio servers shall record `(pid, start time, pgid, cgroup or container)` durably at spawn, and `maosctl stop --offline` shall kill the recorded survivors without the daemon, skip a pid whose start time differs and print it.
- **E42-REQ-04p — Control row:** The story shall add the control row `stop_sequence` (closed) with one test per condition and a planted red.
- **E42-REQ-04q — BREAKING.md entry:** WHEN the halt fence ships on by default, the story shall add a dated `BREAKING.md` entry with a `**Migration:**` line naming the exception key `halt_fence = off` (journaled at boot) and `halt resolve`, so that `check-breaking-md` passes.

## Acceptance from the design

- Under OD-3 B a pending halt adds the reason `halt_pending` only; `halt resolve` removes it and `halt_carry` re-adds it after a restart; the Host key `halt_fence` is on by default with an explicit operator exception. Decided by the operator, 2026-12-25 (OD-3 B, default on): this changes behaviour for every Host that has a halt pending, so the story owes a `BREAKING.md` entry (E42-REQ-04q).
- Until E43 answers `asks/ask-e43-stop-reasons.md`, `settle_tasks` uses `spirit_unloaded` and says so.
- The proposed step budgets (intent 20, fence 5, revoke 10, cancel 50, kill 500, verify 200, settle 50 ms) are planning constants that 42.2 replaces.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-3` (same governance for foreign agents), `INV-9` (kernel size)
- Must not change: `TEARDOWN_BUDGET`, `invoke_halt` and the kernel provider agent; the one permitted kernel edit is the group-leader line.
- Must not change: the use-time token check and the existing `revoke-token` reply fields (new fields are added).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-04c, E42-REQ-04d, E42-REQ-04f | A Worker that traps SIGTERM; a Worker with a forking grandchild; a second Worker under another token | All gone; verdict `effective` | Scenario test |
| E42-REQ-04a, E42-REQ-04b | A failed hold write | Fence applied; `incomplete: intent_not_durable` | Fault test |
| E42-REQ-04g | A host without pidfd | `incomplete: tree_kill_unavailable` | Scenario test |
| E42-REQ-04h, E42-REQ-04i | A task that cannot be settled; an unsettled operation | `incomplete`; `ambiguous` listing it | Fault test |
| E42-REQ-04j, E42-REQ-04k | Restart after a stop; Host killed between `intent` and `record` | Spirit fenced until release; the stop `recovered` | Scenario test |
| E42-REQ-04l | A held log writer during a stop | Kill first; `record` after or `record_pending` | Fault test |
| E42-REQ-04m | A director's resume; a `quarantine-release` while a halt is pending | The halt fence stays | Scenario test |
| E42-REQ-04o | A SIGSTOPped Host; a recorded pid whose start time changed | Survivors killed; the changed pid skipped and printed | Scenario test |
| E42-REQ-04p | Planted: `verify_tree` returns confirmed unconditionally | The grandchild case reports `effective` with a survivor | Planted red |
| E42-REQ-04q | Remove the migration line from the new entry | `check-breaking-md` fails; with the line it passes | Planted red and `cargo xtask check-breaking-md` |

Verify: On a test Host stop a Spirit that holds a SIGTERM-trapping Worker with a forking grandchild and read the verdict `effective`, the rows and the empty check list; restart the Host and see the Spirit fenced; SIGSTOP the Host and run `maosctl stop --offline`; apply the planted red; and read the kernel delta from `xtask kloc-check` (at most zero).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#7-seam-s2-the-stop-sequence
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#11-seam-s6-oversight-that-depends-on-the-process-it-oversees
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (stop, controls.stop_sequence)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13, AD-1)

## Notes

- Decided by the operator, 2026-12-25: OD-3 B (the halt fence is on by default) holds this story no longer. It is a breaking change: a Spirit with a pending halt, which runs on today's Host, is fenced until `halt resolve`.
- Code anchors (main line): the kill is the direct child's pidfd signal (`crates/maos-bin/src/supervision.rs:3768-3779`; header `:20-27`, no pidfd `:36-47`); `stop_binding_by_token` `:2147-2153`; the door handler `operator_door.rs:2934-2985`; the hold store `crates/maos-bin/src/quarantine.rs:1-7`, re-applied at `admission.rs:1825`; E43 ends a queued task `spirit_quarantined` (`directed_task.rs:1043`); `base_command` is `crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:724-732`; the director's pause is `scheduler_loop.rs:458`, `:488`; `maosctl stop` today only journals (`crates/maos-cli/src/cli.rs:54-58`).
- The largest story; the plan checkpoint may split the offline kill into its own. The grandchild fix (`asks/bug-worker-grandchild-survives-kill.md`) is being made on the branch `pch/skill-gate`; at its tip b9e60903 on 2026-12-25 no process-group change is committed yet, so E42-REQ-04d and E42-REQ-04e call it only once it has landed, and until then this story adds the two kernel lines itself with the offset the spine requires.
- A wedged Host cannot run the timed sequence; the offline kill is the untimed answer.
