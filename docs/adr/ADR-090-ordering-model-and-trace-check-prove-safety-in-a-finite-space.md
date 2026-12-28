---
id: ADR-090
title: The ordering model and the trace check prove safety in a finite space, and nothing more
status: Accepted
date: 2026-12-25
---

# ADR-090 — The ordering model and the trace check prove safety in a finite space, and nothing more

The number is the next free one in this tree after ADR-078 with room left for E36, whose design reserves ADR-079 onward;
renumber at merge if the sequence has moved (architect decision, 2026-12-25).

## Decision

The order in which a directed task is committed, logged, dispatched, delivered, terminated and recovered is written down
as a TLA+ model (`docs/formal/TaskOrdering.tla`) and checked by TLC v1.7.4 offline. A second check, `cargo xtask
check-trace`, validates the event order of real runs against the precedence table derived from the model. This ADR states
what each of the three checks (the model, the trace check, the crash suite) proves and what none of them proves.

## What the model proves

Safety, in the modelled finite space, **under atomic durable commits and a single store writer**. Every store transaction
and every log transaction is atomic and durable once its action completes; one process writes the task store at a time;
the router, claim table and frame-id index behave as the design says. TLC explored every reachable state of the three
configurations below with all fourteen invariants of the contract (`unique_scoped_accept`,
`one_acceptance_row_per_task`, `store_commit_before_acceptance_row`, `acceptance_row_before_assignment_row`,
`assignment_row_before_delivery`, `retry_attempt_is_deliverable`, `only_current_attempt_terminalizes`,
`claimed_dispatch_survives_expiry`, `one_terminal_per_task`, `completed_has_stored_result`, `recovery_never_completes`,
`no_delivery_after_terminal`, `checkpoint_covers_committed_rows_only`,
`recovery_classifies_every_task_without_runner`) and one added after review (`acknowledged_only_after_commit`), and found
no violation. The checkpoint is an independent action: a state with delivery done and the checkpoint behind it is
reachable (10 steps), so delivery never waits for a checkpoint (AD-10).

What the model carries beyond the first version (review of 2026-12-25): the acknowledgement is its own action after the
store commit; requests in flight are a bag of counters, so two requests for one key can be in flight together; a replay is
its own action; a runner is registered per Spirit and chosen per boot, so an accepted task whose Spirit never registers is
a state the invariants see.

| Configuration | Scopes (Spirit x key) | Tasks | Requests | Attempts | Crashes | Rotations | Log restores | Erasures | Checkpoints | States generated | Distinct | Depth | Seconds (4 workers, `nice -n 19`) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `intake` | 2 x 1 | 2 | 2 | 1 | 2 | 1 | 0 | 0 | 0 | 8,645,983 | 2,804,136 | 36 | 25 |
| `recovery` | 2 x 2 | 1 | 2 | 2 | 2 | 1 | 1 | 0 | 1 | 5,744,200 | 1,941,204 | 34 | 15 |
| `erase` | 2 x 1 | 2 | 2 | 1 | 1 | 0 | 0 | 1 | 0 | 1,327,177 | 469,449 | 35 | 4 |

The whole of `run.sh all` (three configurations, eighteen mutants, reachability, self-tests) took 2 min 3 s on this
machine with 4 workers. The contract's single product of bounds does not finish: an earlier version had 233 million
distinct states and a growing frontier after 27 minutes, and three requests in the intake bounds needed 17 minutes. The
split is by concern. **Not covered by any configuration:** two tasks together with two attempts each, a log restore
together with an erasure or with two tasks, more than two requests in flight, an erasure with a rotation, and any bound
above the table. Class and assertion requirement are functions of the scope (Spirit `c1` is a re-runnable class, key `k2`
carries an assertion).

**Unmodelled, with the test that covers each** (the store's tests, `crates/maos-task-store/src/tests/`):

| Not modelled | Why it matters | Covered by |
|---|---|---|
| Request fingerprint (a changed text under a known key is a typed conflict) | the model's key lookup ignores text | `accept.rs::a_changed_request_under_a_known_key_is_a_typed_conflict_and_changes_nothing` |
| Replay-window expiry (a late retry is a new request by design) | time is not modelled: the window never elapses, so a key's mapping never expires | `accept.rs::a_live_task_keeps_its_key_mapping_past_the_replay_window`, `accept.rs::an_erased_key_is_refused_until_its_tombstone_expires` |
| Legacy digest match (an imported key replays with no fingerprint) | the model has one digest per scope | `accept.rs::a_legacy_digest_finds_an_imported_mapping_and_compares_no_fingerprint`, `intake.rs::a_legacy_import_repeats_safely_and_its_key_replays_unchecked` |
| The fence (an uncertain commit refuses until an operator clears it) | the model's commits are atomic and durable; an ambiguous one is outside it | `fence.rs::fsync_error_fences_and_refuses_accept`, `fence.rs::a_failed_commit_fences_and_leaves_no_task`, `fence.rs::a_standing_fence_refuses_the_open_before_anything_else`, `task_crash.rs::k02_the_fence_outlives_a_kill_and_the_open_reads_what_committed` |

Each of the eighteen planted mutants (the contract's fifteen and three added after review) yields a counterexample, and
the invariant TLC names is the one the fault should break (`docs/formal/mutants.tsv`; `run.sh mutants` fails on a mutant
that passes or breaks another invariant). One mutant breaks two invariants in one step; the second is checked alone. Two
runs name the same invariant (`claimed_dispatch_survives_expiry`): one reaches it through a log restored alone, the
other through segment expiry, each with the other fault switched off.

| Mutant | Config | Invariant violated | Trace length | States generated |
|---|---|---|---|---|
| `log_only_restore_authorises_redelivery` | recovery | `claimed_dispatch_survives_expiry` | 15 | 52,920 |
| `stale_attempt_terminalizes` | recovery | `only_current_attempt_terminalizes` | 19 | 643,417 |
| `live_erase_leaves_mapping_without_deadline` | erase | `unique_scoped_accept` | 6 | 212 |
| `dispatch_evidence_read_from_frame_id_index` | recovery | `claimed_dispatch_survives_expiry` | 14 | 153,164 |
| `recovered_dispatch_without_assertion_check` | recovery | `recovery_classifies_every_task_without_runner` | 6 | 808 |
| `delivery_before_assignment_row` | recovery | `assignment_row_before_delivery` | 9 | 8,805 |
| `assignment_before_acceptance_row` | recovery | `acceptance_row_before_assignment_row` | 8 | 2,948 |
| `acceptance_row_before_store_commit` | intake | `store_commit_before_acceptance_row` | 2 | 17 |
| `split_key_and_task_commit` | intake | `unique_scoped_accept` | 3 | 12 |
| `retry_reuses_task_id_as_frame_id` | recovery | `retry_attempt_is_deliverable` | 18 | 456,778 |
| `two_terminal_writers` | recovery | `one_terminal_per_task` | 10 | 7,932 |
| `recovery_completes_from_reply_row` | recovery | `completed_has_stored_result`, `recovery_never_completes` | 15; 15 | 134,845; 138,687 |
| `claim_deleted_at_expiry` | intake | `one_acceptance_row_per_task` | 7 | 541 |
| `checkpoint_covers_uncommitted_row` | recovery | `checkpoint_covers_committed_rows_only` | 5 | 105 |
| `recovery_skipped_without_runner` | recovery | `recovery_classifies_every_task_without_runner` | 6 | 1,037 |
| `acknowledged_before_commit` (added after review) | intake | `acknowledged_only_after_commit` | 4 | 20 |
| `two_concurrent_identical_requests_commit_two_tasks` (added after review) | intake | `unique_scoped_accept` | 7 | 366 |
| `spirit_without_runner_leaves_task_open` (added after review) | recovery | `recovery_classifies_every_task_without_runner` | 7 | 1,861 |

Controls of the runner itself (`run.sh selftest`): a mutant that changes nothing is refused; dropping
`only_current_attempt_terminalizes` leaves `stale_attempt_terminalizes` with no counterexample at all, so that invariant is
the only thing catching it; a plant that lets delivery ignore a terminal task is caught only by
`no_delivery_after_terminal`, and dropping that invariant leaves the plant uncaught (none of the mutants reaches
`no_delivery_after_terminal` first, so this plant is what shows the invariant can fail); a delivery guard on the checkpoint
makes the independence state unreachable; a jar of another digest, a deleted map row and a duplicated event name are
refused. Probes outside the committed runner showed the states the invariants guard are reachable in the correct model
(a completed task, a safe re-run, an abandoned attempt, a second delivered attempt, a recovery failure, a no-runner
failure, a reply to a superseded attempt, a log restore, a retired claim).

Some invariants stretch their names, so a reader of the model knows: the contract's mutant
`recovered_dispatch_without_assertion_check` and the re-run class check are held by
`recovery_classifies_every_task_without_runner` (after recovery, a task that needs an assertion is terminal, a re-run
attempt is a safe class that needs none, and no live task belongs to a Spirit without a runner);
`claimed_dispatch_survives_expiry` also forbids a second delivery for a class that may not be re-run; `unique_scoped_accept`
also requires that a mapped key names an existing task of that scope.

## What the trace check adds

`cargo xtask check-trace <trace.jsonl>...` reads JSON lines `maos.task-trace.v1` and fails, naming the first violated edge,
the file line and the sequence number, on any order the precedence table forbids: an edge reversed (19 rows), a repeated
once-only event, work after a terminal commit or erasure, a second terminal commit, a terminal commit by a superseded
attempt, an attempt id claimed by two tasks, an unknown event, a missing id, or a sequence that does not increase. A set
of traces that exercises no precedence edge at all fails too (over the whole set, not per file: a run of imports only, or
one that fenced, holds no edge by itself). It adds one thing the model cannot: **the order of the runs that were
executed.** It reads no Host, store or log, and validates only the traces it is given.

Today the code emits `client_request`, `store_commit`, `replay`, `acknowledge` and `fail_unstarted`; the edges with both
ends in a real run are `store_commit` before `replay`, `acknowledge` and `fail_unstarted`. CI checks the committed sample and
a trace written by a real run of the task store; the graded traces of the crash harness are checked in the crash suite's
own job when it exists. The transition map lists only transitions the code emits (`emitted`) or that a named later story
will emit (`planned`). The other edges are validated by the sample traces and the unit tests until their emitters land.

## What the crash suite proves

The frozen fixture `task-crash-v1` runs the real Host to each declared crash point and grades the outcomes: one permitted
outcome per committed task, zero duplicates under the OD-2 definition. That is the only one of the three that exercises the
Rust, the SQLite files and the process kill, and it does so at the declared points only.

## What none of them proves

- `unbounded_states`: the model holds for the bounds in the table; a fault that needs more tasks, attempts or crashes, or
  the combination the split leaves out, is not excluded.
- `hardware_durability`: the model assumes an atomic durable commit. Storage that acknowledges a write it loses, a partial
  page write or a lying fsync is outside it; the store's fence and `synchronous=FULL` are controls, not proofs.
- `rust_refinement`: no proof links `TaskOrdering.tla` to the code. The transition map and the trace check tie them for the
  runs observed; a code path nobody ran can still reorder.
- `liveness`: only safety is checked. That a queued task is eventually dispatched, a recovery eventually ends, or a
  checkpoint is eventually published is not stated or checked; the model may deadlock (deadlock checking is off).
- `external_exactly_once`: a Spirit that received an attempt may act on it once, twice or never. The model counts
  deliveries to the Spirit and refuses a second one for a class that may not be re-run; it says nothing of an effect in an
  outside system, which is why the re-run class is limited and the first dispatch of an installed Spirit is final.
- `paired_restore`: restoring the task store, the log, the signer state and the sidecar marker to one earlier consistent
  point is invisible to every check here (the same limit as E36's paired restore). The model restores the log alone, to
  the point after its last acceptance or terminal row, and not otherwise; a restore that loses a claim a store marker names
  is a restore fence and outside the model.

## Tools

TLC and a JRE are development and CI tools, run offline from pinned digests (`docs/formal/tools.lock`,
`docs/formal/README.md`). No shipped binary links or bundles them. The jar is v1.7.4, not the v1.8.0 of the contract, because the v1.8.0 assets were re-uploaded after the contract recorded their digest; the README gives the evidence.

## Source

Epic 43, story 43.1, operator ruling OD-4 A (2026-12-24), architect decisions of 2026-12-25. Contract
`_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml`, key `model`.
