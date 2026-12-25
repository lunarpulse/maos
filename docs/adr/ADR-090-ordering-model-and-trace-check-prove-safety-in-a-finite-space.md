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
the router, claim table and frame-id index behave as the design says. TLC explored every reachable state of the two
configurations below, with all fourteen invariants of the contract (`unique_scoped_accept`,
`one_acceptance_row_per_task`, `store_commit_before_acceptance_row`, `acceptance_row_before_assignment_row`,
`assignment_row_before_delivery`, `retry_attempt_is_deliverable`, `only_current_attempt_terminalizes`,
`claimed_dispatch_survives_expiry`, `one_terminal_per_task`, `completed_has_stored_result`, `recovery_never_completes`,
`no_delivery_after_terminal`, `checkpoint_covers_committed_rows_only`,
`recovery_classifies_every_task_without_runner`) and found no violation. The checkpoint is an independent action: a state
with delivery done and the checkpoint behind it is reachable (10 steps), so delivery never waits for a checkpoint (AD-10).

| Configuration | Scopes (callers x keys) | Tasks | Attempts | Crashes | Rotations | Log restores | Erasures | Checkpoints | States generated | Distinct | Depth | Time (8 workers) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `intake` | 2 x 1 | 2 | 1 | 2 | 1 | 0 | 1 | 1 | 104,280,722 | 26,079,310 | 37 | 124 s |
| `recovery` | 2 x 2 | 1 | 2 | 2 | 1 | 1 | 0 | 1 | 995,459 | 317,879 | 33 | 3 s |

The contract's single product of bounds (two tasks and two attempts together, with restore and erasure) does not finish:
TLC had 233 million distinct states and a growing frontier after 27 minutes and was stopped. The split is by concern.
`intake` carries two tasks but one attempt per task; `recovery` carries two attempts but one task. **Not covered by
either:** a second task interleaved with a retry of the first (two tasks and two attempts in one run), a log restore
together with an erasure, and any bound above those in the table. Client requests are one at a time. Time is not
modelled, so the replay window never elapses and a key's mapping never expires; the late retry that is a new request by
design is outside the model. Class and assertion requirement are functions of the scope (caller `c1` is a re-runnable
class, key `k2` carries an assertion).

Each of the fifteen planted mutants of `model.mutants` yields a counterexample, and the invariant TLC names is the one the
fault should break (`docs/formal/mutants.tsv`; `run.sh mutants` fails on a mutant that passes or breaks another
invariant). Two mutants break two invariants in one step; the second of `recovery_completes_from_reply_row` is checked
alone. Two runs name the same invariant (`claimed_dispatch_survives_expiry`): one reaches it through a log restored
alone, the other through segment expiry, each with the other fault switched off.

| Mutant | Config | Invariant violated | Trace length | States generated |
|---|---|---|---|---|
| `log_only_restore_authorises_redelivery` | recovery | `claimed_dispatch_survives_expiry` | 15 | 12,852 |
| `stale_attempt_terminalizes` | recovery | `only_current_attempt_terminalizes` | 19 | 138,708 |
| `live_erase_leaves_mapping_without_deadline` | intake | `unique_scoped_accept` | 6 | 353 |
| `dispatch_evidence_read_from_frame_id_index` | recovery | `claimed_dispatch_survives_expiry` | 15 | 30,882 |
| `recovered_dispatch_without_assertion_check` | recovery | `recovery_classifies_every_task_without_runner` | 7 | 710 |
| `delivery_before_assignment_row` | recovery | `assignment_row_before_delivery` | 10 | 2,757 |
| `assignment_before_acceptance_row` | recovery | `acceptance_row_before_assignment_row` | 8 | 1,713 |
| `acceptance_row_before_store_commit` | intake | `store_commit_before_acceptance_row` | 2 | 37 |
| `split_key_and_task_commit` | intake | `unique_scoped_accept` | 3 | 55 |
| `retry_reuses_task_id_as_frame_id` | recovery | `retry_attempt_is_deliverable` | 18 | 117,273 |
| `two_terminal_writers` | recovery | `one_terminal_per_task` | 10 | 2,531 |
| `recovery_completes_from_reply_row` | recovery | `completed_has_stored_result`, `recovery_never_completes` | 15, 14 | 35,426, 37,847 |
| `claim_deleted_at_expiry` | intake | `one_acceptance_row_per_task` | 7 | 539 |
| `checkpoint_covers_uncommitted_row` | intake | `checkpoint_covers_committed_rows_only` | 4 | 117 |
| `recovery_skipped_without_runner` | recovery | `recovery_classifies_every_task_without_runner` | 7 | 779 |

Controls of the runner itself (`run.sh selftest`): a mutant that changes nothing is refused; dropping
`only_current_attempt_terminalizes` leaves `stale_attempt_terminalizes` with no counterexample at all, so that invariant is
the only thing catching it; a plant that lets delivery ignore a terminal task is caught only by
`no_delivery_after_terminal`, and dropping that invariant leaves the plant uncaught (none of the fifteen mutants reaches
`no_delivery_after_terminal` first, so this plant is what shows the invariant can fail); a delivery guard on the checkpoint
makes the independence state unreachable; a jar of another digest, a deleted map row and a duplicated event name are
refused. Probes outside the committed runner showed the states the invariants guard are reachable in the correct model
(a completed task, a safe re-run, an abandoned attempt, a second delivered attempt, a recovery failure, a no-runner
failure, a reply to a superseded attempt, a log restore, a retired claim).

The invariants cover the contract's mutants by names that stretch in three places, so a reader of the model knows: the
contract's mutant `recovered_dispatch_without_assertion_check` and the re-run class check are held by
`recovery_classifies_every_task_without_runner` (after recovery, a task that needs an assertion is terminal and a re-run
attempt is a safe class that needs none); `claimed_dispatch_survives_expiry` also forbids a second delivery for a class that
may not be re-run; `unique_scoped_accept` also requires that a mapped key names an existing task of that scope.

## What the trace check adds

`cargo xtask check-trace <trace.jsonl>` reads JSON lines `maos.task-trace.v1` and fails, naming the first violated edge,
the file line and the sequence number, on any order the precedence table forbids: an edge reversed (14 rows), a repeated
once-only event, work after a terminal commit or erasure, a second terminal commit, a terminal commit by a superseded
attempt, an attempt id claimed by two tasks, an unknown event, a missing id, or a sequence that does not increase. It adds
one thing the model cannot: **the order of the runs that were executed.** It reads no Host, store or log, and validates only
the traces it is given. From story 43.2 the crash suite feeds it real traces; before that it checks a committed sample.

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
