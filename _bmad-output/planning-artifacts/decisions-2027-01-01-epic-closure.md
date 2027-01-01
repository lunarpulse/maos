# Closing Epics 36 to 39, then Epic 40 (initiative-proven-composable-host)

State measured on `origin/main` `6c84279b`, 2027-01-01. `v1.2.0` is published from `1c1f4cff`; the work below ships in a later release.

## Operator decisions, 2027-01-01

1. The order in section 2 is accepted.
2. Stories 39.2 to 39.7 are `done` once the CI of the E39 fix PR is green at the head to be merged.
3. Epic 36 closes: retrospective action A2 is reviewed and then closed, action A5 moves to the backlog.
4. The `Plan` session orchestrates the closure of the epics.
5. Stories 39.0 and 39.1 were accepted earlier, with limits; they are `done` on `pch/e39-review-fixes` and reach `main` with that PR.

Reviewed by `Plan` on 2027-01-01: accepted with changes, applied here.

## 1. What is left

| Epic | Tickets | Left to do |
|---|---|---|
| 36 | 13 done | Close it: section 6 |
| 37 | 10 done, 3 backlog, 2 dropped | 37.12, 37.13, 37.14, then a second retrospective |
| 38 | 4 done, 7 backlog | 38.5 to 38.7, 38.9, 38.11: code and review fixes to land and records to bring up to date; 38.8; 38.10; retrospective |
| 39 | 8 review, 2 backlog | E39 fix PR, records for 39.0 to 39.7, 39.8, 39.9, retrospective |

## 2. Order

```
merge #113 (zbus)  ->  E38 review-fix PR  ->  E39 review-fix PR
                          |
          +---------------+----------------+
          |                                |
   37.12 -> 37.13, 37.14            38.8 -> 38.10 -> 39.8 -> 39.9
          |                                |
   E37 retrospective                E38 and E39 retrospectives
```

The longest chain is 38.8, 38.10, 39.8, 39.9: each needs the one before it. The E37 work does not depend on it.

Then Epic 40:

1. 40.0, 40.1 and 40.2 (need 35.6, 36.2C, 36.7 and 39.4): they do not wait for the long chain. 40.4 needs 39.9, and the E40 judge named by the operator.
2. 42.0, 42.2, 42.4, 42.5, 42.6 and 42.7.
3. 40.3 (needs 38.9 and 42.4) and 40.5 (needs 38.10, 42.7 and 40.1 to 40.4).

Epic 40 cannot close without step 2.

## 3. Epic closure steps

Each of Epics 37, 38 and 39 closes the same way. An epic is not closed because its last story merged.

1. Every ticket of the epic is `done` or `dropped`, with its plan record current.
2. Every "Done when" line of the epic file has evidence on `main`, including a `discipline` run with every job passed where the line asks for it.
3. `bmad-retrospective` runs over the merged code.
4. The operator accepts or rejects. Open actions get an owner, or a backlog entry.
5. The epic file gets `status: done` and a closing note, as Epic 35's did (`17d0c7c1`).

| Epic | Specific exit work | Who |
|---|---|---|
| 37 | 37.12 first (plan approved, `ready-for-dev`), then 37.13 and 37.14 (no plan yet). Second retrospective. Dispose of actions A6 (v2 bundle reader, operator), A8 (test assertions) and A9 (PRD and "Done when" wording, Sofia). A7 moved to the backlog with 37.9; hold 37.l stays | agent 2038132; `Plan` does A9 |
| 38 | Land `pch/e38-review-fixes`, which also carries PR #112 (38.5 wiring and 38.11; merged into `pch/e38b`, not into `main`). Bring the records of 38.5 to 38.7, 38.9 and 38.11 up to date: they do **not** become `done` when the fix PR merges, because they need the real container and agent proof of 38.10 (earlier operator acceptance). Resume 38.8 from `pch/e38d` (paused). Then 38.10 and the retrospective | agent 2860837 (`Crit`) |
| 39 | Land `pch/e39-review-fixes`. Mark 39.2 to 39.7 `done` under decision 2. 39.8 after 38.10 and 38.11; 39.9 after 39.7 and 39.8 | agent 720 (`bld_pch`), 39.8, 39.9 and the retrospective included; it writes the E41 stories meanwhile |

## 4. Constraints

- One cargo session on the host at a time; sessions agree before they start a run.
- A merge to `main` needs the operator's approval.
- The 42.2 measurement needs a quiet machine with all sessions paused: right after the E38 and E39 fix PRs merge, before 38.8 resumes.
- The Epic 36 closing PR merges after the E39 PR: both append to `_bmad-output/backlog/tickets.toml` at the same place (entry 3 there, 4 and 5 here).
- The 42.x stories that Epic 40 needs: agent 3441132 (`bmad`). Epic 40: `Plan` assigns it later.
- 38.5, 38.6, 38.10, 39.8 and 39.9 are `hitl` tickets: they need the operator during the work.

## 5. Still for the operator

- Epic 36: action A2 was reviewed and the review **failed** (section 6). Whether U1 is fixed in the closing PR, as `Plan` recommends, or goes to the backlog.
- Name the E40 judge before 40.4.
- Action A6 of Epic 37 (build the `maos.audit-bundle.v2` reader, or withdraw it).
- Epic 43 is accepted but has no `status: done`. It is outside this order.

## 6. Epic 36 closure

### A2, the second review (2027-01-01, two independent reviewers, `6c84279b`, by reading; nothing was run)

Both halves failed.

| # | Severity | Finding |
|---|---|---|
| U1 | P1 | `begin` of an uninstall commits its `uninstall_open` rows, releases the adapter lock, and only then registers the Spirit as running (`transparency_log.rs`, after `tx.commit()`). A forget of the same principal by another running uninstall can delete those rows in that gap. If the first uninstall then fails, its retry has lost the subject. Confirmed by reading the code a second time |
| U2 | P1 as reported; disputed | A forget keeps the rows of every running uninstall, not only of the one that asked. The code comment states this intent; the cost is that an erased principal's id can stay until the other uninstall ends or is rerun |
| B1 | P2 | A median paired throughput loss of exactly 15% is refused by floating-point rounding (`compare.rs:625`) |
| B2 | P2 | A missing or zero sample can pass under the 30% backfill bound, because values are not validated before the medians. A NaN sorts last in `median`, so a missing value in a successful run does not fail the gate. Fix it before the next measurement with that harness |
| B3 | P2 | The new tests check `floor_for`, not the verdict that uses it |
| B4 | P3 | `RELEASE-HOLDS.md` has two rows numbered `36-3.k` |

The saved measurements do support the ruled bounds: the five-pair session passes both backfill bounds, and the later ten-pair session passes the steady load.

### Steps

1. Backlog entry 4: split `transparency_log.rs` (action A5).
2. U1: recommended fix in the closing PR (register the running Spirit while the adapter lock is still held; the forget path already takes the two locks in that order). U1 needs two uninstalls of Spirits that share a principal, running at the same time. Waiting for the operator.
3. B4: the backfill cost row of `RELEASE-HOLDS.md` is renumbered `36-3.u`, in the closing PR.
4. Backlog entry 5: U2, B1, B2, B3.
5. Record the A2 result in the retrospective. A1 stays partly open (`request_plan_parity_31_4` was not changed); A3 moved to the backlog with 37.9; A4 is done (#104).
6. Set `status: done` in the epic file, closed as accepted with open items.
