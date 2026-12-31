# CI lean program (2026-12-29)

Follows `ci-release-ready-program-2026-11-14.md`. The decision, the measurements and the retired jobs are in
[ADR-091](../../docs/adr/ADR-091-two-tier-discipline-run.md). This file holds what is done and what comes next.

## Operator rulings, 2026-12-29 and 2026-12-30

1. A pull request runs a merge tier of about 30 jobs. A push to `main` keeps the full run.
2. Retire only jobs proven to be duplicates or read by nobody, and record where each control runs now.
3. Plan, implement and open a pull request. The operator merges.
4. (2026-12-30) `macos-check` runs on `main` only.

## Wave 1: this change

- Merge tier of 27 jobs with one verdict job, `merge-ready`; 70 jobs run on `main` only.
- 12 jobs leave `discipline.yml`: 9 duplicates, one folded into another job, one moved to the nightly run, one unread
  summary.
- A new advisory warns on a pull request and blocks on `main`.
- A cancelled run no longer holds back the next one.
- Caches are saved by merge-tier jobs on `main` only.

Pull request #88 (`ci/lean-gates`) is separate and lands first: time-budget overruns become warnings, a pull request
that changes only ticket documents runs `ticket-docs.yml` alone, and two failing tests are repaired. This change makes
that workflow report `merge-ready`.

First hosted run of the merge tier (52641631552, before #88 was merged in): 258 runner-minutes, 73 minutes from start to
end, red only on the time budget that #88 turns into a warning.

## Wave 2, first item: `workspace-test-suite` in two shards (2026-12-30)

- With a cache the job took 33 to 41 min: about 18 min to set up and build, 19 min to run the tests.
- Shard 2 runs the integration tests whose target name starts with `s` or later and compiles only those. Shard 1 runs
  the whole suite without them. nextest's `--partition` would have compiled all 1,049 test binaries in both.
- Two shards, not more: every shard repeats about 10 min of set-up and fixture builds, and the tests that must run one
  at a time (17 min in all) are mostly in one letter.
- Measured with a warm cache (run 52852089321): shard 1 took 30 min, shard 2 took 24. The whole run took 146 min,
  because its jobs waited for runners.
- Five caches of little use are no longer saved, because the total was over GitHub's 10 GB.

## Wave 2, second item: one wait less at the end of a pull request (2026-12-31)

- In that run `check-test-budget` waited 35 min to work for 2, then `merge-ready` waited 25 min to work for seconds.
- `merge-ready` now judges the time budget itself on a pull request. `main` is unchanged.
- Still open, an operator decision: every merge starts a full run of about 115 jobs on `main`, which competes for the
  same 20 runners. Running only the newest commit when merges pile up would shorten the queue, but a skipped commit
  could not be tagged.

## Wave 2: candidates, in order of expected gain

Measure one week of runs after wave 1 before starting. Averages are of green jobs in the 60 measured runs.

| # | Change | Why | Check first |
|---|---|---|---|
| 1 | Done, see above: split `workspace-test-suite` | It sets the length of every pull request | |
| 2 | Move the whole-package leg of `check-multi-tenant-loom` to the nightly run | The job takes 42 min and that leg runs all of `maos-bin` again | It is not a plain duplicate: it runs the tests in one process to catch shared state. It is a ledger leg |
| 3 | Fold `kloc-check`, `gen-abi-docs`, `check-workspace-count`, `check-corpus`, `invariant-lock` and `check-kernel-baseline` into `xtask-gates` | Each spends about 5 min, mostly building `xtask` | Whether the shared cache from wave 1 already removed that cost |
| 4 | Run the 50 repeats in `a2a-tcp-tests-8-6` nightly, once on `main` | Repeats look for flakes, not regressions | The acceptance criterion names 50 runs |

## Rejected

- **Delete the gates of closed epics.** Release notes, `STABILITY.md` and `RELEASE-HOLDS.md` make claims that rest on
  them. Retiring such a gate means withdrawing the claim, one ADR each.
- **Run everything nightly instead of on `main`.** The release check needs a green verdict on the exact tagged commit.
- **Rerun a failed job until it is green.** Ruled out on 2026-11-14.

## Rule for new jobs

Ask in this order. Does `workspace-test-suite` already run the test? Then add no job. Can it be a step of `xtask-gates`
or `smoke-suite`? Then add a step. Otherwise add a job, and use the rule in ADR-091 to pick its tier.

## Operator action

Branch protection on `main` requires no status check today (the list is empty). After this lands, make `merge-ready`
the one required check. Then a red pull request cannot merge by accident; an administrator can still override it.

Turn off "Require branches to be up to date before merging" at the same time. It is on, and has no effect while the list
is empty. With a required check it makes every open pull request merge `main` and run again after each merge. The cost of
turning it off: two pull requests that pass alone and break together are found by the run on `main`.
