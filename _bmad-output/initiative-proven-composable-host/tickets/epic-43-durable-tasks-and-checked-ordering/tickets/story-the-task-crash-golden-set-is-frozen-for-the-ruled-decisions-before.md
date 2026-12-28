---
id: 0
type: story
title: "The task crash golden set is frozen, for the ruled decisions, before the evaluator exists"
parent: epic-43-durable-tasks-and-checked-ordering
covers: [R1]
okrs: [OKR-7]
invariants: [INV-7, INV-8]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md, xtask/src/check_fixture_frozen.rs, xtask/frozen-fixtures.toml, crates/maos-eval/fixtures/evidence-core-v1, crates/maos-bin/src/directed_task.rs, crates/maos-bin/src/installed_spirits.rs, crates/maos-bin/src/native_task.rs, crates/maos-bin/src/operator_door.rs, crates/maos-bin/tests/directed_task_22_4.rs]
after: ['35.1']
refined: true
hitl: true
risk: high
---

# The task crash golden set is frozen, for the ruled decisions, before the evaluator exists

## Description

The cases that decide OKR-7 are written down and frozen before anything is built that could shape them: one entry per crash case and variant, the crash-boundary manifest, each case's permitted outcome set, the safe-class list the retry cases use, the erasure and restore expectations and the bands the rulings make reachable. Then an evaluator reads that set and a harness's result file, computes the denominator from the task ledger independently of any response, compares sets of ids and never counts, and is run once against today's Host to record a baseline that is never declared passing.

The operator ruled on 2026-12-24: OD-1 B (an empty replay-safe list by default; the only class that can qualify is `native.mira.peer_signal`), OD-2 B (what must not happen twice) and OD-3 A (sixteen stories, 43.0 to 43.15). The fixture is selected for those rulings, so a re-cut of the slice count can never change a frozen manifest. A person runs the evaluator on the baseline result file and sees every acknowledged task, every case id and no passing verdict; plants each fault below and sees it fail by name; and sees the freeze gate fail an evaluator committed before the fixture.

This story builds no Host behaviour and changes no production code path. Kill points that need a hook in code no story has built yet are declared in the manifest and reported `not reachable on this revision`, never as passed.

## Requirements

1. **The fixture holds the whole set, for the rulings** (R1)
   **Given** the tree at the end of this story
   **When** an operator reads `crates/maos-eval/fixtures/task-crash-v1/`
   **Then** it holds `cases.json` (the rulings, the outcome vocabulary and one entry per case and variant of `contract.yaml` `crash_points`, K01 to K41), `crash-boundary-manifest.json` (every distinct point, its kind and the story that builds its hook), `safe-classes.json` (the empty default list and the list the retry cases use), `observations.json` (the named observations, the erasure limits and the two restore cases no case grades), `bands.json`, `generate.py`, `README.md` and `manifest.json`
   **And** each entry names its logical committed tasks, each with the outcomes it may end in, whether a caller saw an acknowledgement, and its delivery bound; a case that leaves the commit uncertain (K02) marks its task optional, and the restore cases that stop the Host (K29, K30, K31, K39) are graded on observations only
   **And** `generate.py --check` regenerates every byte and the invariants, and `generate.py --against-contract` compares cases, points, test names, variants and owners with the contract

2. **The evaluator takes its denominator from the ledger** (R1, OKR-7)
   **Given** the fixture and a result file in which each case lists the ids its ledger holds, each with a label the harness resolved through a channel other than the Host's response, and the outcome the harness read for each id
   **When** `task_crash_eval --mode grade` runs
   **Then** it requires the ledger's labels to equal the labels the manifest declares committed, each label to map to exactly one id, and every committed id to have exactly one outcome from the entry's permitted set, comparing sets of ids and never counts
   **And** it reports the committed ids, the acknowledged ids and the committed-but-not-acknowledged ids as three separate sets, and an acknowledged id missing from the ledger fails

3. **The evaluator fails each wrong thing by name** (R1)
   **Given** a conforming result file with one planted change at a time
   **When** the evaluator runs in grade mode
   **Then** it fails, naming the cause, for each of: zero cases; a missing case; an extra committed id; a committed id with no outcome that no caller saw acknowledged; an acknowledged id missing from the ledger; a second task record for one scoped key; a second outcome; an outcome outside the permitted set; an outcome outside the vocabulary (`interrupted`, `queued`, an unknown reason); a redelivery of a class that is not listed; an attempt delivered twice; an effect seen twice at the receiver; a required observation that was not observed or not measured; a point that was never reached; an empty denominator
   **And** a result file with an unknown field, the wrong schema or an unknown status is refused before any grading

4. **A fixture that is not the frozen set is refused** (R1, INV-8)
   **Given** a copy of the fixture directory with one planted change at a time
   **When** the evaluator loads it
   **Then** it refuses, naming the cause, for each of: an empty case list; a one-byte edit of any file; a file the manifest does not list or lists and the disk lacks; a declared point with no case; a case on an undeclared point; a case whose permitted outcome is outside the vocabulary; a story outside 43.1 to 43.15; and a selection that contradicts the recorded ruling (any retry case or a "Good reachable" band under OD-1 A, a delivery bound above one for a class that is not listed under OD-2 B, a ruling the fixture is not written for)
   **And** a graded run also requires the register's tree digest and a source root, so it cannot grade a fixture it cannot prove frozen or a point it cannot prove reachable

5. **A baseline is recorded and never passes** (R1)
   **Given** the result file of a run on today's Host
   **When** the evaluator runs in baseline mode
   **Then** the report names every case id, every acknowledged task and every committed id, records each difference from the frozen expectation as a finding that does not fail the record, carries the verdict `baseline_recorded` and no word `pass` anywhere in a case status or verdict, and reads every band `not_graded`
   **And** integrity faults still fail it: a missing case, zero cases, an id with an outcome that the ledger never held, a point claimed reached with no hook in the source, a hook declared in the source for a case reported not run

6. **A point with no hook is reported as such** (R1)
   **Given** a manifest point that no source file declares
   **When** the evaluator runs
   **Then** the case is reported `not reachable on this revision`, listed in `boundaries_not_reachable`, and a graded run fails on it
   **And** the hooks are found by their quoted names in `crates/*/src` outside `maos-eval`, so the fixture, the evaluator and the tests never declare one

7. **The harness stops a real Host at a named point** (R1)
   **Given** a Host built with the cargo feature `crash-points`, or today's Host watched through its transparency log
   **When** the harness runs a case
   **Then** it SIGKILLs the process the moment the announce line `crash-point <name>` appears on its standard output, or the declared log row is readable, reaps it, and reports `not_reached` (never a kill) when the child exits first or the point does not come within the deadline
   **And** the primitives are std-only and tested against `sh`, so no Host and no paid call is needed to prove them

8. **The freeze gate holds the order** (R1, AD-12)
   **Given** the register `xtask/frozen-fixtures.toml`
   **When** `cargo xtask check-fixture-frozen` runs
   **Then** a row `task-crash-v1` exists in state `draft` with an `[[epic_order]]` rule whose implementation paths are only paths new to Epic 43 and whose subject pattern matches stories 43.1 to 43.15 and not 43.0
   **And** an evaluator commit that precedes the commit that added the manifest is an `order-violation`, and the correct order is clean

9. **The baseline record says what ran and what could not** (R1)
   **Given** the tree at the end of this story
   **When** an operator reads `docs/testing/e43-task-crash-baseline.md`
   **Then** it lists the five cases that run on today's code with the log event each kills at and what it stands in for, the cases that cannot run with the reason, the exact command lines, and every figure that needs a run marked `TO BE MEASURED`

## Which cases run on today's code

Today's Host has a transparency log and no task store, no attempt table and no crash-point hook. A case can be run only where an event the log already shows stands near the declared point. Five of the 51 entries run:

| Entry | Kill event today | What it stands in for |
|---|---|---|
| K07 | the accept row `task.<id>:accepted` readable, acknowledgement already held | after the acknowledgement |
| K11 / installed_unknown | the `TaskAssign` row readable, runner frozen with SIGSTOP | mid turn, installed Spirit |
| K12 / unsafe_class | the reply row readable | after the reply row, before the terminal state |
| K20 | an accept row readable while two identical keyed asks race, then one retry after restart | concurrent identical requests across a kill |
| K22 / native_only | the accept row readable, then a restart whose cast holds only the native Spirit | restart with no remaining target |

The other 46 are `not reachable on this revision`. Forty-four need a crash-point hook that no code declares (the point is named in the manifest with the story that builds it); three of those (K09, K11 / native_peer_signal, K12 / peer_signal_safe) also need the replay-safe list and an A2A peer task for the native signal class, which no story has built. Two (K22 / installed_only and no_target) need a path this harness has not verified: a native Spirit task through the door, and a Host started with an empty cast. Each entry's `today` field says which.

## Invariants & Boundaries

- Binding invariants: `INV-7` (no drift from the objectives), `INV-8` (golden sets first).
- Must not change: Host behaviour. This story adds a fixture directory, an evaluator module and command in `maos-eval`, a test harness, a register row and rule and one record. No production code path changes.
- Must not change: the fixture after the freeze. A correction is `task-crash-v2`, a new row and an explicit regrade.
- Policy cases are not in this fixture: the policy gate is not a graded key result.
- No new dependency. `walkdir`, `sha2`, `serde`, `serde_json` and `thiserror` are already dependencies of `maos-eval`; the harness uses `rusqlite`, `hex` and `ulid`, already dependencies of `maos-bin`, and `maos-eval`, already one of its dev-dependencies.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Req 1 | Read the fixture; run `generate.py --check` and `--against-contract` | 51 entries over 39 points; byte-identical regeneration; no difference from the contract | The two commands |
| Req 2, 3 | A conforming result with one planted change at a time (the list in requirement 3) | `task_crash_eval --mode grade` fails naming each cause; the conforming file passes | `cargo test -p maos-eval --test task_crash_evaluator` |
| Req 3 | Three planted wrong evaluators (count-based, acknowledged-based, vocabulary-blind) | Each passes a planted result the real evaluator rejects | Same test file |
| Req 4 | A copy of the fixture with one planted change at a time | The load refuses naming each cause; a ruling contradiction names the case | Same test file |
| Req 5, 6 | The baseline result file | `baseline_recorded`, no pass, every band `not_graded`, unreachable cases reported as such | Same test file; the recorded run |
| Req 7 | `sh` children that print the announce line, exit early, stay silent or have no piped output | SIGKILL at the line; `ExitedEarly`, `Timeout` and `NoStdout` otherwise; no process left | `cargo test -p maos-eval --test task_crash_kill` |
| Req 8 | The register on a repo where the evaluator commit precedes the fixture commit | `order-violation` naming that commit; the right order is clean | `cargo test -p xtask the_registered` |
| Req 9 | Read the record | Five cases listed; `TO BE MEASURED` where a run is needed | Reading; then the measurement run |

Verify: from a clean checkout run `python3 crates/maos-eval/fixtures/task-crash-v1/generate.py --check`, `cargo test -p maos-eval --test task_crash_evaluator --test task_crash_kill`, `cargo test -p xtask check_fixture_frozen`, then `cargo xtask check-fixture-frozen` (passes with the row a draft). Change one byte of `cases.json`: the evaluator names `file-changed`. Run `cargo test -p maos-bin --test task_crash_baseline_43_0 -- --ignored --nocapture` and then `task_crash_eval --mode baseline` on the file it writes (`docs/testing/e43-task-crash-baseline.md` has the command lines).

## References

- epic — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/epic-43-durable-tasks-and-checked-ordering.md (R1, key results, denominator, operator decisions)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering.md#3-identities-and-the-measurement (denominator)
- architecture — the same file, #9-crash-matrix
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml (measurement, fixture, crash_points)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-12)
- story form and gate — story 36.0 (`xtask/src/check_fixture_frozen.rs`, `xtask/frozen-fixtures.toml`, `crates/maos-eval/fixtures/evidence-core-v1/`)

## Notes

- **Commit order (AD-12).** Two commits, in this order: (1) the fixture directory and the register row and rule, with the evaluator absent; (2) the evaluator, its command and tests, the harness, the xtask test, the baseline record and this story. The rule lists the evaluator's paths, so the reverse order fails `check-fixture-frozen`. The row stays `draft` until the operator freezes it by setting `tree_sha256` from `--print-digest task-crash-v1` and `state = "frozen"`; the evaluator's `--print-tree-digest` prints the same digest and must be compared once.
- **Decision (this story): the ledger is the denominator, labelled by the harness.** The contract says each case declares which logical tasks its kill point leaves committed and the evaluator requires the manifest set and the ledger set equal. Task ids are minted at run time, so the equality is over labels: the harness labels each ledger id through a channel other than the Host's response (on today's revision, the ids a caller was handed for a key; from 43.3, the store's key mapping). An id the harness cannot label gets the label `?` and is an extra id.
- **Decision: integrity and expectation findings.** Integrity findings (a missing case, an id with an outcome that the ledger never held, a hook claim the source contradicts) fail every run. Expectation findings fail a graded run and are recorded by a baseline, which is how today's `interrupted` state can be recorded without being accepted.
- **Decision: K11 has two variants** (`installed_unknown`, `native_peer_signal`). The contract gives K11 no variants; the design's row says "by class as K09 and K10" and the test is named `..._by_class`. `generate.py` records the split so a comparison with the contract does not accept any other.
- **Decision: lost acknowledgements.** K04 and K06 carry a committed task that no caller retries; K03, K05 and K19 retry under the key. This is how the denominator's "commit whose acknowledgement was lost, with no retry" is in the fixture.
- **Resolved (operator, 2026-12-25): case range.** The ticket said K01 to K36; the contract has K37 to K39, and K40 and K41 were added for `log_fault`. The fixture holds K01 to K41 (51 entries over 39 points).
- **Resolved (operator, 2026-12-25): K12, K13, K14.** Recovery reads the store only, and the store cannot tell whether a reply row existed. The reason `interrupted_after_reply` is removed from the contract (v0.4.1) and the design; an unsafe task killed after its reply was journaled fails `interrupted_effect_unknown`.
- **Resolved (operator, 2026-12-25): `log_fault`.** K40 (the acceptance append fails: `failed:accept_audit_unavailable`, zero deliveries) and K41 (the assignment row append fails after the dispatch marker: `failed:dispatch_refused`, zero deliveries) were added to the contract and the design. K41 uses the kept reason `dispatch_refused` because the router delivers only when its row write returns `Written`; `dispatch_evidence_unavailable` stays for a failed store marker.
- **Limit.** The ticket's note says the evaluator fails a manifest point no code declares once its story has landed. The evaluator has no record of which stories landed. It scans the source for the declared hooks: a baseline reports the point `not reachable on this revision`, a graded run fails on it, and a hook found in the source while the case is reported not run is an integrity fault.
- **Limit.** `generate.py` and the evaluator were written in one session by one builder, as the ticket assigns. Independence rests on `generate.py --check`, which re-reads the fixture without any evaluator code.

- **Review round (2026-12-25), before the freeze.** Twelve findings were taken:
  1. A `fault` point is never killed; the outcome is read live and again after one clean restart (`outcome_unchanged_across_restart` on K40 and K41). K41 stays `failed:dispatch_refused` with zero deliveries.
  2. `answer_seen_survives_restart` left K12, where no answer exists; for K15 and K17 it means the read after restart 1 equals the read after restart 2.
  3. `deliveries` and `attempts` are exact per task (K09 1, K10 0, K11 native 2, K12 safe 2, K32 2, K34 2); a re-run that has no delivery fails the Good band.
  4. K22 (three variants) and K35 name a setup kill point (`accept.after_marker`); K07's hook is defined to stop the process before the enqueue wakes the pump.
  5. `ledger_at_kill` is read while the Host is dead and must survive, id and label, into the final ledger.
  6. A graded run proves its provenance: `crash-points` build, `task_store_ledger`, runner-side delivery counts, the announce line as trigger, no preparation task, evidence files whose digests the evaluator recomputes, and a hook that is code in a `crash-points` file, not a comment.
  7. Deliveries are counted at the receiving runner. 8. The manifest gives each point `fires_on` and `needs_source_hook`, and an arming rule per kind.
  9. `hook_story` is the story that writes the hook; K34 moves to 43.8 (it needs attempt 2) and K36 to 43.6 (it needs the terminal commit); a case may not precede its hook story.
  10. No v1 case has an effect receiver. 12. The restore fences pin no code (`typed_fence_reported`); K15 has `completed`, `halted` and `failed` variants; `tests/second_reader.py` derives outcomes and deliveries from the design's section 9a table without reading `generate.py`.
  11 concerns the baseline record and is closed in `docs/testing/e43-task-crash-baseline.md` after the re-run.
