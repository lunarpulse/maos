---
id: ADR-091
title: A pull request runs the merge tier; main runs everything
status: Accepted (operator ruling 2026-12-29)
date: 2026-12-29
---

# ADR-091 — A pull request runs the merge tier; main runs everything

ADR-079 onward is reserved for E36 and ADR-090 is taken, so this is the next free number. Renumber at merge if the
sequence has moved.

## Context

Measured on the 60 `discipline` runs from 2026-12-25 to 2026-12-29:

| Fact | Value |
|---|---|
| Runner time, all 60 runs | 32,039 min (pull requests 25,811; `main` 6,228) |
| One run in which every job passes | about 900 min in 128 job legs |
| Concurrent jobs GitHub gives this account (peak seen) | 20 |
| Time a job waits for a runner, p50 / p90 | 9 min / 43 min |
| Pull-request runs superseded and cancelled | 34 of 53 |
| `main` runs that were green | 2 of 7 |

Every pull request paid for the release verdict, which only `main` needs. The reds did not come mainly from old gates:

- `check-test-budget` was red in 11 runs. Pull request #88 makes an overrun of up to twice the budget a warning.
- The five red `main` runs came from the time budget, a new RustSec advisory, two failing tests and a cancelled macOS
  job. None was traced to a product regression.
- Old gates cost runner slots, and several ran what `workspace-test-suite` had already run.

The dependency cache did not work either. It held 14.3 GB against a 10 GB limit, and every entry listed belonged to one
pull request. The logs of the failed jobs show "No cache found" 37 times and one full hit.

## Decision

1. **Two tiers.** A pull request runs the 26 jobs in `merge-ready.needs`, and `merge-ready` is its verdict. Every other
   job is skipped by `if: github.event_name != 'pull_request'`. A push to `main` and a `workflow_dispatch` run every job.
2. **Release evidence is unchanged.** `aggregate`, `v1-0-ship-gate` and `release-ready` judge what they judged before,
   less the retired jobs below, and `check-release-precondition` still reads them on the tagged commit. They do not run
   on a pull request.
3. **An advisory is not a change in the pull request.** There `cargo deny` blocks on bans, licences and sources, and
   warns on advisories. On `main` it blocks on all four.
4. **A superseded run stops.** `check-ship-gate-completeness` is `!cancelled()`, not `always()`. It used to build for a
   median of 5 minutes after the cancel while the next run waited.
5. **One cache policy.** Five merge-tier jobs save a cache, and only on `main`. The jobs that only build `xtask` share
   one. At first ten jobs saved one. That was more than the 10 GB GitHub keeps, and the largest and most useful cache,
   the one of `workspace-test-suite`, was evicted within a day.
6. **No gate table in a pull-request comment.** GitHub's check list and the job summary show the same results.
7. **Every pull request gets a `merge-ready`.** `discipline.yml` does not run when only ticket documents changed, so the
   job in `ticket-docs.yml` reports under that name there. When other files changed too, both workflows run and the
   `ticket-docs.yml` job is called `ticket-tree`, so it cannot stand in for the real verdict.
8. **`macos-check` is in the release tier** (operator ruling 2026-12-30). It was in the merge tier at first. On commit
   82a6d2c1 GitHub found no macOS runner for it in three attempts, and every other merge-tier job had passed.
9. **On a pull request the time budget is a step of `merge-ready`** (operator ruling 2026-12-31). `check-test-budget`
   and `merge-ready` ran one after the other, each for minutes or seconds, and each waited for a runner: 35 and 25
   minutes in run 52852089321. On `main` the job stays, because the release gates read it by name.

### How to choose a tier

A job belongs in the merge tier when it is the only one that compiles a feature set, judges the committed tree, or
covers the active initiative (now the evidence core and durable tasks). Otherwise it belongs in the release tier.
`xtask/tests/ci_tiers.rs` fails when a job is in neither tier or in both.

## Retired jobs

The run used as proof is `main` run 52426368634 (green). Its nextest report lists every test binary below as passed.

| Retired job | What it ran | Where it runs now |
|---|---|---|
| `nfr-aud-14-intent-lineage-corpus` | `maos-kernel-core::intent_lineage_corpus_v0` | `workspace-test-suite` |
| `a2a-loopback-corpus-v0` | `maos-a2a` unit tests and three integration binaries | `workspace-test-suite` |
| `intent-lineage-a2a-extension-6-3` | `maos-eval::intent_lineage_corpus_load` | `workspace-test-suite` |
| `intent-lineage-6-4-extension` | the identical command | `workspace-test-suite` |
| `nfr-scale-4-rate-limit-isolation` | `maos-providers::rate_limit_isolation_nfr_scale_4` | `workspace-test-suite` |
| `manifest-n-minus-1-test` | `manifest_n_minus_1_test`, `manifest_n_minus_1_compat` | `workspace-test-suite` |
| `fr59-yank-propagation-5min` | `maos-registry::fr59_yank_propagation_within_5min_test` | `workspace-test-suite` |
| `smoke-onb-1-7-5b` | `maos-eval::onb_1_self_trial` | `workspace-test-suite` |
| `multi-provider-drift-tests` | the `check_multi_provider_drift` tests of `xtask` | `workspace-test-suite` |
| `bench-audit-query-latency` | one bench in correctness mode; no fan-in read it | a step of `founder-loop-bench`, which `aggregate` reads |
| `check-air-gap` | an advisory symbol scan; no fan-in read it | `ci-nightly.yml`; `air-gap-netns-witness` stays the blocking control |
| `v1-5-ship-gate` | a summary of other jobs; no fan-in read it | nothing: `v1-0-ship-gate` and `xtask-gates` carry its inputs |

**What is lost.** A retired job named its test binary, so deleting the binary was a red job. `ci_tiers.rs` keeps that:
it fails when one of these files is deleted or one of its tests is ignored.

## Consequences

- Replaying the 60 runs with the merge tier gives 13,782 runner-minutes instead of 32,039, 57 % less. This counts
  neither the retired jobs, the cache change nor the later moves of `macos-check` and `check-test-budget`. A pull
  request goes from 128 job legs to 28.
- A pull request that is red for another reason does not show a time-budget overrun until that reason is fixed.
- **Some regressions surface on `main` after the merge.** In the replayed runs that is at least two: a Homebrew recipe
  lint and one leg of `check-j1-two-host-signed-run`. Before merging a change to packaging, sandboxing or cross-host
  code, run `gh workflow run discipline.yml --ref <branch>`.
- **A macOS compile error surfaces on `main`, and only the push that caused it shows it.** `macos-scope` reads the pushed
  range, so the next push that touches nothing platform-sensitive is green again without a fix. Fix a red `macos-check`
  before the next merge. The pre-tag rehearsal (tag procedure, step 6) is what stops a broken macOS build from shipping.
  A dispatched run always includes `macos-check`.
- When `macos-check` on `main` got no runner, run the failed jobs of that run again. Nothing was judged, so this is not
  a retry of a red result.
- A pull request still takes about as long as `workspace-test-suite`, the longest job. It took 52 min on average, and
  33 to 41 min with a cache. Since 2026-12-30 it runs in two shards.
- Whoever merges watches the `main` run. A red `main` blocks a release tag, as before.
