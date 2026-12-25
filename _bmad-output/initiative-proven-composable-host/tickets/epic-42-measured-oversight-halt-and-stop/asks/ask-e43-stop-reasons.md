# Ask of Epic 43 (for the E43 architect), from Epic 42 design v1.1.0

Written text only; no E43 file is edited by E42's design. Source of the need: the stop sequence of story 42.3 ends a running or queued task of the stopped Spirit (step `settle_tasks`), and E43's own contract says "the Spirit's turn already in flight cannot be recalled by E43 (stop is E42's)" (`contract.yaml:233` of the E43 worktree `/mnt/build/wt/e43/_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/`). Read 2026-12-25.

## What E42 needs from E43

1. **A stop reason.** E43's `failure_reasons` (`contract.yaml:176`) hold `session_ended`, `spirit_unloaded` and `spirit_quarantined` but none that says an operator stop ended the task. E42 asks for one additive closed reason, for example `stopped_by_operator`, with the same typed-reason rule as the others (E43 `contract.yaml:178`: a typed reason an operator or peer sees today must not degrade). Until E43 answers, 42.3 uses `spirit_unloaded` and says so in its record.
2. **One call for the stop path.** E42 ends tasks only through E43's single terminal authority (`terminalize(task_id, attempt_id, proposal)` conditional on `state = running` and the current attempt, `contract.yaml:150`), never by writing a row. Please confirm a proposal of state `failed` with the new reason is accepted at any point of a running attempt and is idempotent against a terminal commit that already won (`AlreadyTerminal`).
3. **A queued task.** A task that is `queued` behind a stopped Spirit has no attempt. Please confirm how it ends (the reasons `spirit_unloaded` or `spirit_quarantined` today) and that a stop reason is accepted there too.
4. **The stop's hold.** E42 now writes a durable quarantine hold with cause `stop` before it acts (`crates/maos-bin/src/quarantine.rs:1-7`) so a stop survives a restart. Please confirm that E43's retry recheck ("Spirit running and not quarantined", `contract.yaml:173`) and its recovery read that store for a hold of any cause, so a task queued behind a stopped Spirit is not started after a restart.
5. **`halted` is untouched.** E42 does not resolve halts; a task already `halted` stays `halted` and the stop does not change its word (E39 reads it, `contract.yaml:118-121` of E39).

## What E42 does not ask

No change to the task-store schema beyond the one reason, no new state and no resumable stop.
