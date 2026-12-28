# task-crash-v1

The frozen golden set of Epic 43 story 43.0: what a Host must do with an accepted directed task
when it is killed, faulted or restored at each declared durable boundary. It grades OKR-7. It is
written from `contract.yaml` v0.4.1 (`crash_points`, `measurement`, `fixture`,
`attempts_and_recovery`) and the design's section 9 crash matrix, with the operator rulings of
2026-12-24 applied: **OD-1 B** (the replay-safe list is empty by default; the only class that can
qualify is `native.mira.peer_signal`), **OD-2 B**, **OD-3 A** (sixteen stories).

Frozen means frozen. A change is a new version directory (`task-crash-v2`), a new row in
`xtask/frozen-fixtures.toml` and an explicit regrade; `cargo xtask check-fixture-frozen` enforces it.
Policy cases are not here: the policy gate is not a graded key result.

## Files

| File | Holds |
|---|---|
| `cases.json` | The rulings, the outcome vocabulary and one entry per case and variant (51 at v1). |
| `crash-boundary-manifest.json` | Every declared point, its kind and the story that builds its hook, and the line a Host prints when it stops there. |
| `safe-classes.json` | The empty default list, the list the retry cases use, and the classes that can never qualify. |
| `observations.json` | The named observations a case may require, the erasure limits and the restore cases no case grades. |
| `bands.json` | Which OKR-7 bands the rulings make reachable and the cases each needs. |
| `generate.py` | The only author of the JSON files and of `manifest.json`. `--check` re-reads them and checks their invariants. |
| `tests/second_reader.py` | Derives each case's outcomes and deliveries from the design's section 9a table and checks them against `cases.json`, without reading `generate.py`. |
| `manifest.json` | Digest and size of every other file (`maos.golden-fixture.v1`). |

## A case entry

`id` is `K12` or, with a variant, `K12/unsafe_class`. `point` names the boundary; `contract_test` is
the test name the contract gives it; `story` owns it. `tasks` are the logical tasks the kill point leaves
**committed**, by label:

- `required` false means the commit is uncertain (K02): the task may or may not be in the ledger.
- `ack` is `required` (some caller saw an acknowledgement), `never` (a commit nobody saw acknowledged,
  which is in the denominator all the same) or `either`.
- `permitted` is the set of outcomes the one terminal outcome must come from: `completed`, `halted`,
  `orphaned` or `failed:<reason>`. `interrupted` is never stored and never shown, so it is not here.
- `deliveries` is the exact number of deliveries of the task over all attempts, and `attempts` the exact number
  of distinct attempts delivered. Each attempt is delivered at most once, so they are equal. More than one is
  allowed only for a class listed in `safe_classes` (OD-2 B). A re-run that is claimed and has no delivery, or an
  answer made up from a reply row, fails on the count.

`observations` are names from `observations.json`; the result must show exactly that set, compared as
sets. `grading` `observations_only` cases (the restore fences) have no task because the Host does not
start. `effect_receiver` says a fixture receiver that enforces the effect key is present, and the
effect count is graded only against it (no v1 case has one: an installed Spirit has no effect-key field and a
peer signal task has no effect). `setup`, when present, names a kill point the harness arms first, so the
state the case starts from is the same every run. `today` says whether this case can run on the revision the
fixture was written against, and how.

## The result file and the denominator

The harness writes one result per entry (`maos.task-crash.result.v1`). Its `ledger` lists every task id
the task store's ledger holds for the case after the final restart, read from the store and not from any
response, each with the logical label the harness resolved it to. `ledger_at_kill` is the same read made
while the Host was dead, before the restart: every id in it must still be in `ledger` with the same label, so a
task that recovery lost and a retry recreated under its key cannot pass. `tasks` lists what the harness learned
of each id (whether a caller saw it acknowledged, its outcomes, deliveries per attempt). The evaluator compares
sets: ledger ids against the labels the manifest declares, ledger ids against ids with exactly one permitted
outcome. Acknowledged ids are reported beside the committed set, never instead of it.

**Deliveries are counted at the receiving runner**, never from log rows: a row is missing exactly where the
count matters (a faulted append, an expired segment, a restored log). `host.delivery_count_source` says which.

On a revision with no task store the ledger is read from the `task.<id>:accepted` rows of the transparency
log, and the result says so in `host.ledger_source`; the deliveries are `TaskAssign` rows
(`host.delivery_count_source = task_assign_rows`). A graded run accepts only `task_store_ledger` and `runner`,
a Host built with `crash-points`, a trigger equal to the case's announce line, no preparation task, and
evidence files whose digests the evaluator recomputes.

## Crash points

`crash-boundary-manifest.json` declares each point with its `kind`, `fires_on` (the moment it fires, and how it
is armed when one function serves several: `event=accepted`, `step=N`), the story that writes its hook and
whether a source hook is needed. A point is announced by a Host built with the cargo feature `crash-points`: it
prints `crash-point <name>` on standard output. The shipped build has none of this.

* `kill`: the Host stops there and the harness sends SIGKILL.
* `fault`: the Host injects an I/O error and prints the line; **it is never killed**. The harness reads the
  outcome live, and again after one clean restart (`outcome_unchanged_across_restart`), so a kill cannot land
  before the failure commits and turn the case into another one.
* `restart`, `restore`, `input`: no source hook. The harness restarts under a changed condition, restores
  files, or injects a late input. A `restart` case names a `setup` kill point first, so the task it restarts with
  has the same state every run.

A point whose hook no code declares is reported as `not reachable on this revision` and is never graded as
passed.

## Authorship

`generate.py` was written by the story 43.0 builder from the contract before any evaluator existed. The
story assigns the builder both the fixture and the evaluator, so independence rests on `generate.py
--check`, on `--against-contract` (names, points, owners), and on `tests/second_reader.py`, which derives the
permitted outcomes and delivery counts from the design table without reading `generate.py`.
