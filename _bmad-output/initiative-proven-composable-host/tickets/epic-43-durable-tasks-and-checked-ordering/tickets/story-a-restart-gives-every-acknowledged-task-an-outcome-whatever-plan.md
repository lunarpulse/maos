---
title: 'pch/43.8 A restart gives every acknowledged task an outcome, whatever runners exist'
type: feature
ticket: 8
created: '2026-12-28'
status: in-review
baseline_revision: 'ffee91be'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-a-restart-gives-every-acknowledged-task-an-outcome-whatever.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-bin/src/directed_task/recovery.rs
  - crates/maos-bin/tests/task_crash/cases/recovery.rs
  - crates/maos-bin/tests/task_crash/cases/peer.rs
---

# What changed

- `DirectedTasks::recover` (pass 1) and `boot_complete` (pass 2) replace the interim rule; `RecoveryReport`,
  `RecoveryState`.
- The door gets the task registry whenever intake is open, so a task is readable and replayable with an empty cast.
- `interrupted_after_reply` joins `FAILURE_REASONS` (22), with a parity test against `contract.yaml`.
- A missing halt resolution is restored from its `halt.resolve` decision row.
- Hooks `recovery.mid_pass` and `terminal.stale_attempt`; trace events `boot`, `recover`, `boot_complete`.
- `dispatch.after_marker_then_expiry` moved after the delivery: before it no assignment row exists to expire, and K33
  requires one delivery (a defect of 43.5's placement).
- Controls `task_recovery`, `task_assertion_gate`.

# Deviations from the story

1. **K22/installed_only targets native Mira** and restarts with installed Spirits only; the other two variants target an
   installed Spirit. The three variants together are each cast without a runner for its target.
2. **K35 sets `requires_assertion` in the store** while the Host is dead. That is what an accept with an assertion
   stores; the assertion itself is never stored.
3. **K34 is injected by a crash-points hook**, although the manifest says no source hook is needed: the Host holds the
   store's lock while attempt 2 runs. A native attempt has no reply route, so the late reply is offered to the
   mailbox's validator with the Host's two attempt ids.
4. **`max_dispatches` is not passed into `begin_attempt`** (a 43.4 review note): recovery's gate is the only path that
   returns a dispatched task to `accepted` and it checks the bound; a second check there would leave the task queued.
5. **No face refuses to bind while `Booting`**: the state is exposed for E39; in the current composition every face
   binds after pass 1.

# Verification (2026-12-28)

- Graded task-crash run: 35 of 35, twice; `check-trace` passes on every trace.
- `maos-bin`, `maos-iac`, `maos-audit`, `maos-task-store`: the only new failure was the air-gap gate on
  `RecoveryRules::default`, fixed; the other 8 are the known environment failures. Journey crate 27 of 27.
- Local gates and `docs/formal/run.sh map` pass.

# Review of 43.6 to 43.8 (2026-12-28, one fresh-context pass)

- Fixed, each with a test that failed first: a log written before 43.6 kept the three-kind claim `CHECK`, so no
  `halt_resolved` claim could be written; a halt resolved before its task committed stayed unannotated until a reboot.
- Fixed: `publish` returned without waking anyone when the idle tick had logged the row first.
- Fixed: 43.7 had dropped the `session_end_tests` module.
- Not changed, operator question: a `requires_assertion` task whose attempt was already marked ends
  `assertion_not_replayable`, as `contract.yaml` requires; a caller may read that as "nothing ran".
