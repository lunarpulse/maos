---
id: 9
type: story
title: "Door and peer retries survive every boundary: the external witness for holes 6 and 7"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R10]
okrs: [OKR-1]
invariants: [INV-5, INV-6]
context: [crates/maos-bin/src/operator_door.rs, crates/maos-bin/src/a2a_authority.rs, crates/maos-bin/src/verify_exercises.rs, docs/controls/failure-modes.toml, RELEASE-HOLDS.md]
after: [8]
refined: true
hitl: false
risk: high
---

# Door and peer retries survive every boundary: the external witness for holes 6 and 7

## Description

The one external witness that closes OKR-1 holes 6 (atomic door acceptance) and 7 (durable A2A message id), as two offline legs that fail independently. Hole 6: concurrent and post-restart keyed door asks at every acceptance and receipt boundary (K01 to K07 and K15 to K20 of the frozen suite), a changed-request retry, an unreadable store, a lost completion row and a retry after the replay window. Hole 7: a peer repeats one messageId concurrently and across a kill and gets one task; another peer or Spirit is a distinct scope; changed content is `InvalidParams`; consent, quotas and the no-assertion rule are unchanged. Both legs also witness the published window. The witness asserts from the store ledger and the log, never from the handler's own answer. The legs `claim.hole6.door_idempotency` and `claim.hole7.a2a_message_id` join `maos verify --offline`, both holes close in the failure-mode table, and the `RELEASE-HOLDS.md` rows are rewritten here.

## Requirements

- **R10 (43.9; OKR-1 holes 6 and 7):** When a door client retries a scoped key, or an A2A peer a scoped message id, after any acceptance or receipt crash boundary, restart or concurrent submission, the Host shall return the original task or a typed conflict and never accept a second task while the task is live or inside its published window; each hole closes only with its own offline witness.

## Acceptance from the design

- **Two legs, independent.** `claim.hole6.door_idempotency` and `claim.hole7.a2a_message_id` are added to the claim legs of `maos verify --offline` (`verify_exercises.rs`, each a `Spec`), each built on its own production path over a scratch store, scratch log and scratch registry root; a failure of one does not make the other pass or fail.
- **Hole 6 witness.** For a keyed door ask: concurrent identical requests; a kill and restart at each acceptance and receipt boundary (K01 to K07, K15 to K20, graded by the frozen suite on a `crash-points` build); a changed-request retry (typed conflict, never a replay); an unreadable store (refused, nothing queued); a lost completion row (the retry succeeds through its own row naming the original operation); a retry inside and after the replay window. Result: one task per key, one operation id, and a conflict for changed content.
- **Hole 7 witness.** One peer repeats one messageId concurrently and across a kill and gets one task; a different peer or a different Spirit with the same messageId is a distinct scope and gets its own task; changed content under a known messageId is `InvalidParams`, not `Internal`; consent, quotas and the rule that a peer task carries no assertion are unchanged.
- **Window.** Both legs show the published window: a live task's key never expires, and a key retried after the post-terminal window is a new request as published, with the window present in the ask answer, GET and the A2A view metadata.
- **Evidence source.** Each leg asserts from the store ledger (committed ids and outcomes) and from the log (acceptance rows, claims), never from the answer the handler gave, and reports counts per scope.
- **Table and rows.** `docs/controls/failure-modes.toml` closes holes 6 and 7 with these witnesses; `RELEASE-HOLDS.md` rewrites B5's key sentence (delivery and retries) and the hole rows, the exit note of Epic 35 (`:529`, which says holes 6 and 7 stay open) and every limit the epic keeps: unkeyed retries, legacy keys, the old-binary detection limit, the window itself.
- **Closing rule.** Neither hole is reported closed by this story's tests alone: each closes only when its own offline leg passes on the tree (INV-6).
- **Leg registry.** `SPECS` grows from 18 to 20; every test that counts or lists the legs (`claims_hold_35`, the verify corpus tests) is updated, and the control-map check of story 43.15 expects seven legs.

## Crash hooks and frozen cases

This story declares no crash-point hook and turns no new frozen case green; it re-uses the hooks and cases of 43.2 to 43.8 as boundaries for its witness (K01 to K07 and K15 to K20 are graded by their own stories). Its legs run those boundaries through the production paths under the `crash-points` build in the witness job; the shipped binary has no hooks.

Grading rule (proposed, Sofia 2026-12-25): the evaluator has no subset mode and a graded run with a missing case is an integrity failure, so a story turns its cases green by their `task_crash::kNN_*` tests in `crates/maos-bin/tests/task_crash/`, each of which builds a one-case result file and asserts its permitted set with the evaluator library; the full `task_crash_eval --mode grade` run is story 43.15's.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-6` (no gaps in implementation)
- Must not change: The production accept path: the witness exercises it and adds no second path; a planted second path is what makes the hole 6 leg fail.
- Must not change: The five existing legs (`claim.hole1` to `claim.hole5`) and their results.
- Must not change: What a client or peer sees: shapes and codes of earlier stories.
- Must not change: The frozen fixture, the evaluator and the kernel.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req R10 (leg 6 passes) | `maos verify --offline` on the integrated tree | `claim.hole6.door_idempotency` passes with the boundary results listed | Offline run. Planted red: none needed; the next two rows are its reds |
| Req R10 (leg 6 fails alone) | Plant a second accept path outside the store; separately plant a pre-store replay lookup in `admit` | Leg 6 fails naming the path; leg 7 still passes | Planted edits, restored. Planted red is the check itself |
| Req R10 (leg 7 passes) | `maos verify --offline` | `claim.hole7.a2a_message_id` passes | Offline run |
| Req R10 (leg 7 fails alone) | Plant an in-memory-only message-id dedupe | Leg 7 fails; leg 6 still passes | Planted edit, restored |
| Req R10 (one task per key) | Concurrent identical asks and peer sends; kill at accept boundaries; restart | One committed task per scoped key in the ledger; both callers hold the same id | Ledger comparison. Planted red: lose the key mapping on restart: two ledger rows and the leg fails |
| Req R10 (conflict, refusal) | Changed text under a key; changed body under a messageId; unreadable store | Door: typed conflict; A2A: `InvalidParams`; unreadable: refused and nothing queued | Leg checks. Planted red: answer the changed request from the replay: the leg fails |
| Req R10 (lost completion row) | Kill after the accept transaction before the first completion row; retry | Retry succeeds; its row names the original operation | Leg check. Planted red: `ReceiptMissing` for this case: the retry fails and the leg fails |
| Req R10 (scopes) | Same messageId from another peer; from the same peer to another Spirit | Distinct tasks | Leg check. Planted red: scope by messageId alone: one task and the leg fails |
| Req R10 (window) | Day-eight retry of a live task; a retry after the post-terminal window | Original task for the first; a new request for the second; the window is in the answers | Simulated clock. Planted red: expire a live key at the window: a second task and the leg fails |
| Req R10 (table) | `cargo xtask check-failure-modes` and a text check of the table | Holes 6 and 7 closed with their witnesses; rows rewritten | Gate run and text test. Planted red: close a hole without its leg: the gate fails |
| Registry | Tests counting the claim legs | They expect 20 specs and seven claim legs | Test run. Planted red: add a leg without updating the tests: the count test fails |

Verify: Run `maos verify --offline` and see `claim.hole6.door_idempotency` and `claim.hole7.a2a_message_id` each pass; plant a second accept path and see only hole 6 fail; plant an in-memory message-id map and see only hole 7 fail; read the failure-mode table and the rewritten rows.

## Code grounding

Opened in `/mnt/build/wt/e43` (branch `pch/e43`, story 43.0 built; stories 36.1, 36.2-A and 36.2-C merged, 36.2-B and 36.2-D not) on 2026-12-25. Where the story adds code the list names the file to create.

- `crates/maos-bin/src/verify_exercises.rs:38` `Spec`, `:50` `pub const SPECS: [Spec; 18]`, `:158-198` the claim legs (`claim.hole4`, `hole1`, `hole3`, `hole5`, `hole2`: each `Spec { id, invariant, meaning, adapter, limit, produce }`), `:2035-2200` the hole 4 witness (scratch registry root, `Produced`, `Unavailable`) as the pattern, `crates/maos-bin/src/verify_hole2.rs` as the pattern for a leg in its own file; the header table at `:18-22` lists the legs and their evidence.
- `crates/maos-bin/src/verify.rs` and `crates/maos-bin/tests/claims_hold_35.rs` (Epic 35's exit test reads `maos verify --offline` back against the `closed` rows of `docs/controls/failure-modes.toml`): updated for two more legs.
- `crates/maos-bin/src/operator_door.rs:3508` `accept_admitted`, `:3745` `replayed_ask`, `:3845` `admit`; `crates/maos-bin/src/a2a_authority.rs:180`, `crates/maos-bin/src/a2a_listener.rs:760` `accept_error`: the production paths the legs drive.
- `crates/maos-task-store` ledger and `crates/maos-iac` log claims: the evidence the legs read.
- `RELEASE-HOLDS.md:147` row B5, `:149` row B7, `:529` the Epic 35 exit note ('Holes 6 and 7 stay open'), `docs/controls/failure-modes.toml`: the rows to rewrite; the frozen cases and the harness of 43.3 to 43.8.

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (requirements, key results, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#5-seam-c2-intake-and-migration
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (release.control_map, intake)

## Notes

- Contradiction, proposed ruling (Sofia, 2026-12-25): the entry says the witness covers K01 to K07 and K15 to K20 of the frozen suite, which require the `crash-points` build and real processes, while `maos verify --offline` is an in-process exercise over scratch roots (every existing leg is). Proposed: the leg exercises the production accept paths in process over a scratch store, with the kill boundaries driven by the store's crash hook through a child process the leg spawns; where a child cannot be spawned the leg reports `Unavailable`, never a pass, as the hole 4 leg does.
- The closing of a hole is judged on its own leg; the epic's wording that the legs 'fail independently' is the acceptance for this story.
- No new requirement is owned by this story beyond R10; hole 3's configuration qualifier is 43.15's.
