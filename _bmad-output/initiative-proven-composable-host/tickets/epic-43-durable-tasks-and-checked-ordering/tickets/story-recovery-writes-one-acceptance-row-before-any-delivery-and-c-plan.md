---
title: 'pch/43.4 Recovery writes one acceptance row before any delivery, and claims retire safely'
type: feature
ticket: 4
created: '2026-12-25'
status: in-review
baseline_revision: 'f6535cdb'
route: full
risk: high
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-recovery-writes-one-acceptance-row-before-any-delivery-and-c.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-iac/src/adapter/transparency_log/task_claims.rs
  - crates/maos-bin/src/directed_task/acceptance.rs
  - crates/maos-task-store/src/log_markers.rs
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R5 (epic); INV-1, INV-5, INV-11; AD-9; the frozen cases K03, K04, K05, K06, K19 and K40.

**Problem:** The accept row is written by a panicking writer whose result is swallowed, a kill between the store commit and that row leaves a task whose row nobody can tell is missing, and nothing makes the row once: a retry after rotation and expiry cannot tell never written from written and expired.

**Approach:** A fallible append-once on the log adapter writes the row and a permanent claim in one transaction under the rotation gate; the store's `acceptance_logged` marker, set after the row or its claim exists, is the only thing that lets a task be queued; boot repairs whichever a kill left missing, before any intake and before any Spirit registers; claims retire in three idempotent steps once the task is terminal, its terminal row is logged and its replay window has passed.

## Boundaries & Constraints

**Always:** Order is store commit, row, marker, queue. Every existing log writer keeps its panicking I2 behaviour. No row or claim carries task text, answer or assertion. No store transaction is open while the log is called, and no registry mutex is held while the rotation gate or the writer lock is taken. A claim is deleted only by the retirement path on a connection that registered `maos_tlog_writer()`.

**Never:** Change E36's rotation, expiry, scrub or checkpoint results; the frozen fixture or evaluator; the kernel (`maos-kernel-core` gains no line); the content of the assignment and reply rows (43.7); the terminal authority (43.6).

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| I1 | Kill after the store commit (K03) | `accept.after_store_commit` | boot appends the row once, sets the marker, the task runs once; the keyed retry gets the original | none |
| I2 | Kill inside the append (K04) | before `COMMIT` | no row, no claim; boot writes them once | none |
| I3 | Row committed, marker not (K05) | after `COMMIT` | boot finds the claim, writes nothing, sets the marker | none |
| I4 | Marker set, not queued (K06) | `accept.after_marker` | the restart queues the task, no second row | none |
| I5 | Rotation and expiry between kill and restart (K19) | segment sealed, expired | the claim names the original frame; no second row | none |
| I6 | Append fails (K40) | injected I/O error | `failed:accept_audit_unavailable`, zero deliveries, same after a clean restart (which writes the rows it is owed) | typed |
| I7 | Claim table unreadable | table renamed | nothing inserted, the task ends `failed:accept_audit_unavailable` and never runs (renegotiated by the operator, 2026-12-28) | `RowError::Uncertain` |
| I8 | Retirement killed after step 1, 2 or 3 | claims due | boot finishes the pending step; one metadata row; the counter falls once | repeat is a no-op |
| I9 | Day-eight reboot of a retired task | `claims_retired = 1` | nothing to repair, nothing queued | none |

</frozen-after-approval>

## Code Map

Created: `crates/maos-iac/src/adapter/transparency_log/task_claims.rs` (claim table and triggers, `append_task_event`, `retire_task_claims`, `task_claim`, `task_claim_count`), `crates/maos-iac/src/crash.rs`, `crates/maos-task-store/src/log_markers.rs` (two markers, the reconciliation reads, retirement steps 1 and 3), `crates/maos-bin/src/directed_task/acceptance.rs` (`confirm_acceptance`, `journal_terminal`, `reconcile_acceptance`, `reconcile_terminal`, `sweep_claims`), tests `claims.rs`, `log_markers.rs`, `task_log_43_4.rs`, harness cases K03 to K06, K19, K40.
Edited: `transparency_log.rs` (module, schema init at both open paths), `rotation.rs` (hook `rotation.mid_seal_and_after_expiry`), `directed_task.rs` (`TaskHost` takes `RowWrite` and `RowError`, `write_store_opened`, `retire_claims`; `accept_as`, `release`, `requeue_candidates`, `finish`, pump idle sweep), `main.rs` (reconciliation at the one boot point), `task_boot.rs` (global trace sink), `audit_rotation.rs` (`rotate_and_expire` event), `crash_points.rs`, six test fakes of `TaskHost`, `failure-modes.toml` (two rows), `RELEASE-HOLDS.md` 43-4.a, `BREAKING.md`, the run guide, the transition map, the release scan script.

## Tasks & Acceptance

- [x] Append-once with a permanent claim, immutable and delete-guarded; claim bytes charged at insert and released exactly at retirement.
- [x] Marker before queue on every path (`release`, requeue at registration, the pump's own guard).
- [x] Boot reconciliation: store_opened claim, acceptance rows, terminal rows, pending retirements; the idle pump sweeps every ten minutes.
- [x] Terminal rows go through the same append (completed included) because the marker that retires claims needs them; the terminal authority stays 43.6's.
- [x] Events emitted: `acceptance_append`, `acceptance_marker`, `enqueue`, `rotate_and_expire`; `terminal_append` and `claim_retire` for a task that ended without an attempt.
- [x] Graded harness cases K03, K04, K05, K06, K19, K40 and their `task_crash::kNN_*` tests (not run: no cargo this session).
- [ ] Everything above is unrun: the commands are in the report of the session that wrote this plan.

## Rulings and deviations (read before the cargo session)

1. **48 bytes.** The contract says release "bytes plus 48 per row", the counter adds 8 per row (`ROW_OVERHEAD_BYTES`). A release that differs from the charge would drift the counter, so a claim is charged `columns + 40` through `charge_row` (which adds its 8), the 48 the contract names, and the same figure is released from the `counted_bytes` column of the claim row. A claim written where no `tlog_state` exists has `counted_bytes = 0` and releases nothing (so a Host that activates the evidence store later never releases bytes it never counted). The column is an addition to the contract's four.
2. **No upgrade backfill.** A task the 43.3 build accepted has both markers at 0 and no claim; the first boot writes one more acceptance row (and one terminal row) for each still inside its window. Stated in 43-4.a and BREAKING.md. A backfill by reading the log would have made the restore fence of 43.11 need a cutover time.
3. **`store_opened`** is the claim `store:<store id>` with the intent `task.store:opened`, so a replaced store writes its own claim and the older one stays visible to 43.11.
4. **Trace events.** `terminal_append` and `claim_retire` are emitted only where the terminal commit is itself in the trace (`current_attempt IS NULL`, ended by `fail_unstarted`), because the checker's edges need a terminal-commit event and 43.6 adds those for a task that ran. The planned `checkpoint` event is not emitted: its source, `publish_head`, is 36.2-D's.
5. **`task_log::...` test names** of the story are the functions `append_error_fails_task_and_never_delivers` and `retirement_killed_between_steps_never_fences_a_healthy_task` in `tests/task_log_43_4.rs`.
6. **The model.** No change to `TaskOrdering.tla`: acceptance after a terminal commit, the marker, the terminal row and the claim retirement are actions it has; the three-step retirement refines `RetireClaims` and no invariant reads the state between step 2 and step 3.

## Review round 2026-12-25 (Fable, then Main): changes

1. A committed task whose row or marker cannot be settled is ended `accept_audit_unavailable` (an uncertain claim table too); only when the end itself fails does the caller read "accepted, not delivered, settled by the next start". `EndUnstartedOnDrop` and its panicking-fake test are deleted: the append never panics.
2. The OTel projection ends a window only on the four terminal rows, ignores reply and orphan rows (attempt-keyed) and metadata rows, and lets pid-0 repaired accepts coexist. Test: `maos-telemetry/tests/task_rows_43_4.rs`; hold 23-3.i and 43-4.a (6).
3. The claim sweep runs in every root whose store is open (`set_sweeps` switches it off for a test); one pass retires at most 256 tasks.
4. `begin_attempt` starts only a task with `acceptance_logged = 1` (store test `a_task_without_its_acceptance_marker_begins_no_attempt`). The `max_dispatches` bound is passed into `begin_attempt` by 43.8.
7. `ensure_claims` no longer registers `maos_tlog_writer()`; only the in-memory constructor does.
9. BREAKING item 3 and 43-4.a (3) now say every task of a 43.3-build store, with pid 0 and the `actor` again.
11. `acceptance_append` is recorded once per task by `TaskStore::trace_event_once` (also for `AlreadyExists`), so a kill between the append's commit and its event passes at the next boot; a trace with a marker and no append still fails the checker. Test `the_acceptance_event_is_recorded_once_even_when_a_kill_cut_it_off`.
12. Lock-order test `append_and_retirement_follow_the_lock_order_and_release_every_lock`.
Kept with a comment, for 43.8: `abandon_attempt`, `attempt`, `dispatches_possible`, `may_rerun`. Kept because tests read them: `task_claim_count`, `ClaimsRetired.released_bytes`, `AttemptContext.effect_key` (the effect-key tests).

### Merge task for 36.2-D (finding 8)

When 36.2-D lands, `maos_tlog::activate::rebuild_store` (`activate.rs`, `insert_state`) resets `tlog_state.store_bytes` to 0 while claims keep their `counted_bytes`. After the merge: make the rebuild charge `SELECT COALESCE(SUM(counted_bytes + 8), 0) FROM transparency_log_task_events` (the cost of a claim is `row_cost(counted_bytes)`), in the rebuild's own transaction. Test to add beside `claims.rs`: `Fx::active()`, append two claims, run the rebuild, assert `store_bytes` equals the two claims' `task_claim_charge`, retire both and assert it returns to 0 and never went below. Planted red: leave the rebuild at 0, then the retirement floors at 0 and `rotation_due` fires early; the test's first assertion fails.

## Planted reds (run 2026-12-26: every row below fails its named test, sources restored and `cmp`ed)

Run notes: the retirement-counter red needed a nonzero counter base (`claims::a_claim_is_charged...` now appends another task's claim first); the marker-before-queue red needs all three guards removed (`release`, the pump, `begin_attempt`: defence in depth); `acceptance_append`-on-`Written` is caught by `task_log_43_4::the_acceptance_event_is_recorded_for_a_row_found_by_its_claim`, not by the store-crate test; the telemetry red needs `--features iac-reader`; the `maos run`-root sweep has `task_log_43_4::a_root_that_does_not_adopt_the_backlog_still_retires_its_own_claims`. Finding 8 (36.2-D merge): `maos_tlog::activate::rebuild_store` now charges the surviving claims (`charge_surviving_task_claims`), proven by `checkpoint_tests::review::a_rebuilt_evidence_store_keeps_the_claim_table_and_charges_the_claims_again` (red: remove the call). No test pins `SWEEP_PASS_CAP` (256) or finding 7's writer registration: not planted.

Added in the review round: marker-failure arm leaves the task accepted (`a_marker_that_cannot_be_set_ends_the_task_and_it_never_runs` fails by its detail text), sweep gated on `adopts_backlog` again (`maos run` root: no test; read `maybe_sweep`), drop `acceptance_logged = 1` from `begin_attempt` (`a_task_without_its_acceptance_marker_begins_no_attempt`), emit `acceptance_append` only on `Written` (`the_acceptance_event_is_recorded_once_even_when_a_kill_cut_it_off`), end a window on a `claims_retired` row (`task_rows_43_4`).


| Control | Mutation | Test that must fail |
|---|---|---|
| once | random frame id in `append_task_event` | `claims::a_second_append_returns_the_original_frame_id_and_inserts_nothing` |
| marker before queue | `release` and the pump guard ignore `acceptance_logged` | `task_log_43_4::the_marker_alone_lets_a_task_be_queued` |
| append error | swallow `RowError::Unavailable` in `accept_as` | `task_log_43_4::append_error_fails_task_and_never_delivers`, graded K40 |
| uncertain table | insert on `ClaimsUnreadable` | `claims::an_unreadable_claim_table_inserts_nothing_and_says_so` |
| expiry | delete the claim with the segment | `claims::rotation_and_expiry_leave_the_claim_and_no_second_row_appears` |
| retirement counter | release in step 1 | `claims::a_claim_is_charged_at_insert_and_released_exactly_once_at_retirement` |
| budget | skip `charge_claim` | `claims::a_long_run_leaves_the_claim_table_and_the_counter_where_they_started` |
| reconciliation | append without the claim | `task_log_43_4::boot_writes_every_missing_row_once_and_a_second_boot_changes_nothing` |
| `store_opened` | write it with a fresh frame id | `task_log_43_4::the_store_opened_claim_exists_once_with_the_store_id` |
| controls | name a missing test in a failure-modes row | `cargo xtask check-failure-modes` |

## Lines that need the 36.2-D merge

- `task_claims.rs` `has_counter_table`, `charge_claim`, `release_claim`: counting is exercised only by the tests that create `tlog_state` themselves (`Fx::active`); on a Host nothing creates it until 36.2-D's `activate` runs, so claims are uncounted (counted_bytes 0) until then.
- `k19.rs`: the story's "E36's expiry evidence is present" needs `tlog_expired` rows, which exist only after the Host activates the evidence store (`TransparencyLogAdapter::start_evidence`, `checkpoint.rs:649` in `/mnt/build/wt/36.6`); the case reads claim and live rows only.
- `transition-map.md` row `checkpoint`: emitter is `publish_head` (36.2-D).
- Textual merge conflicts: the module and `pub use` block and `initialize_main` of `transparency_log.rs`; `rotate_through` in `rotation.rs`; `Cargo.toml` features of `maos-iac`.
- `maos_tlog::activate::rebuild_store` drops only `TABLES`; `transparency_log_task_events` is not one, so a rebuild keeps the claims. Confirm after the merge.

## Signatures not compiled (check first)

`rusqlite 0.31`: `Transaction::prepare_cached` on a `Transaction`, `query_map(&[&dyn ToSql], ..)`, `create_scalar_function` flags; `TransparencyLogAdapter::redaction.redact` returning a `Vec<u8>`; `FrameOrigin::Kernel as i64`; `FrameFilter::default()` limits in `query_frames`; the in-memory adapter creating the claim table through `ensure_claims`; `Fx::rotate` and `expire_segments(90, u64::MAX / 2)` in `claims.rs`; `TaskLog::retire_claims`'s use of `TaskLogError` copies.
