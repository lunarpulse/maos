---
id: 4
type: story
title: "One stop sequence writes its intent first, kills the whole tree and says effective only when the tree and the tasks are confirmed"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-04]
okrs: [OKR-6]
invariants: [INV-5, INV-3, INV-9]
context: [crates/maos-bin/src/foreign/stop.rs, crates/maos-bin/src/a2a_view.rs, _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bin/src/supervision.rs, crates/maos-bin/src/operator_door.rs, crates/maos-bin/src/quarantine.rs, crates/maos-bin/src/admission.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-bin/src/directed_task.rs, crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs, crates/maos-kernel-core/src/capability/mod.rs, crates/maos-cli/src/cli.rs, docs/controls/failure-modes.toml]
after: [0, 2, '35.9', '43.6']
refined: true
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
- **E42-REQ-04e — Group leader:** The sequence shall use the process group that a Worker child already leads, and the story shall make no kernel edit for it.
- **E42-REQ-04f — Verify tree:** The sequence shall confirm the tree gone by empty cgroup, empty group (`kill(-pgid, 0)` giving ESRCH) or container inspect, and name any residue.
- **E42-REQ-04g — No tree primitive:** WHERE the host has no pidfd or the tier has no tree primitive, the verdict shall be `incomplete` with `tree_kill_unavailable`, never `effective`.
- **E42-REQ-04h — Settle tasks:** The sequence shall end the target's running and queued tasks `failed` through E43's terminal rule with a stop reason, and this step shall be part of `effective`.
- **E42-REQ-04i — Verdict:** The sequence shall return `effective` only with the hold durable, the tree confirmed gone, the tasks settled and the after-stop list empty; otherwise `incomplete` naming the steps; and shall list unsettled operations as `ambiguous` and print calls in flight and `spend_after_stop`.
- **E42-REQ-04j — Restart:** WHEN the Host restarts after a stop, the hold shall be re-applied at the Spirit's admission and its queued task shall end `spirit_quarantined` or the stop reason, until the operator runs `quarantine-release`.
- **E42-REQ-04k — Mid-stop death:** IF the Host dies between `intent` and `record`, THEN the restart shall record the stop as `recovered`.
- **E42-REQ-04w — Survivors at restart:** WHEN a restart finds a stop hold with no `record`, the Host shall kill the recorded survivors, as the offline stop does, before it writes `recovered`.
- **E42-REQ-04l — Acts first:** The kill steps shall not wait on the log writer or on a lock another operation holds, and `record` shall wait for the writer within a stated bound or print `record_pending`.
- **E42-REQ-04m — Fence set:** A Host-side fence reason set (`quarantine_hold`, `stopped`, `halt_pending`) shall be the only writer of `set_quarantined` in `maos-bin`, and a director's resume or a `quarantine-release` shall not lift another reason.
- **E42-REQ-04r — Kernel fence stays:** WHEN the last Host reason of a Spirit is removed, the Host shall keep the fence that the kernel's revocation applier set on that Spirit.
- **E42-REQ-04s — A halt holds the queue:** WHILE `halt_pending` is the only reason of a Spirit, its queued tasks shall wait and not end; they shall start after `halt resolve`, and the hold shall survive a restart.
- **E42-REQ-04t — A stop ends the queue:** WHILE `quarantine_hold` or `stopped` is set, a queued task of the Spirit shall end as it does today, whether or not a halt is pending.
- **E42-REQ-04u — The caller sees the wait:** WHILE a task is queued behind a halt of its Spirit, an A2A caller shall read `SUBMITTED` with `blockedBy` `halt`.
- **E42-REQ-04v — Foreign runs:** WHERE the Spirit has a foreign run, the sequence shall call E38's hooks and shall build no second path.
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
- Must not change: `TEARDOWN_BUDGET`, `invoke_halt`, the kernel provider agent and every file under `crates/maos-kernel-core/src`.
- Must not change: the use-time token check and the existing `revoke-token` reply fields (new fields are added).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-04c, E42-REQ-04d, E42-REQ-04f | A Worker that traps SIGTERM; a Worker with a forking grandchild; a second Worker under another token | All gone; verdict `effective` | Scenario test |
| E42-REQ-04a, E42-REQ-04b | A failed hold write | Fence applied; `incomplete: intent_not_durable` | Fault test |
| E42-REQ-04g | A host without pidfd | `incomplete: tree_kill_unavailable` | Scenario test |
| E42-REQ-04h, E42-REQ-04i | A task that cannot be settled; an unsettled operation | `incomplete`; `ambiguous` listing it | Fault test |
| E42-REQ-04j, E42-REQ-04k | Restart after a stop; Host killed between `intent` and `record` | Spirit fenced until release; the stop `recovered` | Scenario test |
| E42-REQ-04w | The Host killed between `intent` and `record` with a live Worker | After the restart no process of the tree; then `recovered` | Scenario test |
| E42-REQ-04w | Planted: the boot skips the kill | The Worker survives the restart | Planted red |
| E42-REQ-04l | A held log writer during a stop | Kill first; `record` after or `record_pending` | Fault test |
| E42-REQ-04m | A director's resume; a `quarantine-release` while a halt is pending | The halt fence stays | Scenario test |
| E42-REQ-04r | A Spirit the revocation applier fenced, with a halt that is then resolved | Still fenced | Scenario test |
| E42-REQ-04s | A halt with two tasks queued behind it; restart the Host; resolve the halt | Both stay `queued` across the restart, then run | Scenario test |
| E42-REQ-04t | The same queue, then a stop while the halt is pending | Both tasks end with the stop reason or `spirit_quarantined` | Scenario test |
| E42-REQ-04u | Real Mira halts; a second A2A caller's task waits behind it | `SUBMITTED` with `blockedBy` `halt` over a real A2A call | Scenario test |
| E42-REQ-04v | A stop of a Spirit with a foreign run | The five hooks ran once each, in order | Scenario test |
| E42-REQ-04s | Planted: `halt_pending` read as `Quarantined` by the pump | The queued tasks end `spirit_quarantined` | Planted red |
| E42-REQ-04o | A SIGSTOPped Host; a recorded pid whose start time changed | Survivors killed; the changed pid skipped and printed | Scenario test |
| E42-REQ-04p | Planted: `verify_tree` returns confirmed unconditionally | The grandchild case reports `effective` with a survivor | Planted red |
| E42-REQ-04q | Remove the migration line from the new entry | `check-breaking-md` fails; with the line it passes | Planted red and `cargo xtask check-breaking-md` |

Verify: On a test Host stop a Spirit that holds a SIGTERM-trapping Worker with a forking grandchild and read the verdict `effective`, the rows and the empty check list; restart the Host and see the Spirit fenced; SIGSTOP the Host and run `maosctl stop --offline`; apply the planted red; queue two tasks behind a halt, restart, resolve and see both run; and read the kernel delta from `xtask kloc-check` (zero).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#7-seam-s2-the-stop-sequence
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#11-seam-s6-oversight-that-depends-on-the-process-it-oversees
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (stop, controls.stop_sequence)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13, AD-1)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- Decided by the operator, 2026-12-25: OD-3 B (the halt fence is on by default) holds this story no longer. It is a breaking change: a Spirit with a pending halt, which runs on today's Host, is fenced until `halt resolve`.
- Decision (operator, 2027-01-01): while a halt is pending, tasks for that Spirit wait and do not fail. Design D17 would end them: `halt_pending` goes through `set_quarantined`, and `pump` ends the queue of a quarantined Spirit as `spirit_quarantined`. So the Host answers the pump with a waiting state when `halt_pending` is the only reason; the pump already waits on `SpiritRunState::NotRunning` (`directed_task.rs:1502-1541`).
- Decision (operator, 2027-01-01): the proof on real Mira that a task queued behind a halt reads `SUBMITTED` with `blockedBy` moved here from stories 39.2 and 39.7 (E42-REQ-04u).
- Code anchors (re-read on 6c84279b): `signal_kill` `crates/maos-bin/src/supervision.rs:3768`; no pidfd `:36-47`; `stop_binding_by_token` `:2146`; the door handler `operator_door.rs:2982`; the hold store `crates/maos-bin/src/quarantine.rs:1-7`, re-applied at `admission.rs:1876`; the director's pause is `scheduler_loop.rs:458`, `:488`; `maosctl stop` today only journals (`crates/maos-cli/src/cli.rs:54-58`).
- The writers of `set_quarantined` are `quarantine.rs:168` and `yank_policy.rs:173` in `maos-bin`, and two in the kernel: the revocation applier (`revocation/applier.rs:176`) and the unload, which clears it (`scheduler_loop.rs:561`). The applier's fence has no Host reason, so a plain recompute on `halt resolve` would lift it; E42-REQ-04r guards that.
- The grandchild fix has landed: `base_command` spawns the Worker as a process-group leader (`crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:742`) and `group::reap_group` kills the group (`security/sandbox/mod.rs:275-310`). `signal_kill` still signals the leader only, because that thread is not the reaper; the pump kills the group when the leader has exited. This story needs no kernel line for the tree kill.
- The foreign stop hooks and `stop_foreign_run` are on the main line (`crates/maos-bin/src/foreign/stop.rs:88-184`); their review fixes are on `pch/e38-review-fixes`. Build on the merged form.
- The largest story; the plan checkpoint may split the offline kill into its own.
- A wedged Host cannot run the timed sequence; the offline kill is the untimed answer.
