---
epic: epic-evidence-quality
date: 2026-12-03
verdict: rejected
criteria: declared
headless: true
---

# Retrospective — Evidence quality and operating decision

## Epic summary

| Tickets | State | Evidence scope |
|---|---|---|
| 2.1–2.2 | Done, imported | PRs #38 and #40; first real-model reference and separate decision/exact fields. |
| 2.3–2.5 | Done, imported | [v1–v3 archive crosswalk](../../migration-record.md#private-evaluations); historical, not fresh or mutually matched results. Original plan-to-prompt/rubric proof is incomplete for v3. |
| 2.6 | Done, operator-approved | Frozen [charter](tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter), `e4e81255f9766a3e042e4d20e91230598f940394`. |
| 2.7 | Built; waiting for hosted landing | [Scorer](tickets/story-make-the-private-evaluation-reproducible-without-publishing-plan.md); `e4e81255..d0dfab4c`, two scoped commits verified with `git_evidence.py`. |
| 2.8 | Built; evidence closure pending | [Four-arm measurement](tickets/story-run-a-matched-old-versus-revised-prompt-holdout-plan.md); plan baseline `69020c1b`; actual measurement source `2398d248` plus the archived local model pin diff. Exact hook deadline-miss counts and separate operator approval of the pre-recorded cutoff are missing. |
| 2.9 | Built; no rollout | [Operating disposition](tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md); plan baseline `69020c1b`; observed thresholds leave no qualifying condition, but evidence closure remains inconclusive. |

The runtime epic is out of scope. Imported tickets did not carry per-plan Git baselines; use their crosswalk rather than fabricate a shared range. 2.7 remains `built`, not merged; 2.8 and 2.9 remain `built` pending evidence closure. The epic stays `in-progress`.

## Findings

| View / lens | Finding and evidence | Disposition |
|---|---|---|
| Contract / adversarial | Receipt replay across plans and undercounted inference calls could pass the initial scorer. | Fixed in `d0dfab4c`; score reproduction showed no result changes. |
| Experiment / edge-case hunter | A stale score could outlive its missing report; model/prompt mislabeling, a disabled verifier, or 30 instead of 15 as the stratum false-ready denominator could distort interpretation. | Fixed in retained offline verification and summary. Missing-report and optimized execution checks refused invalid evidence. The exact run did not enter the experimental runner's write-failure path; its invalid-arm accounting on that path is not certified by this execution. |
| Tests / verification-gap | Tests didn't isolate group-ID collisions, ordered abstention flags, refusal diagnostics, or settled late latency; SHA checks alone did not reproduce the scoring. | Tightened public fixtures and independently reproduced all scores against the original artifacts. |
| Measurement / acceptance | `hook did not complete` is broader than a specific timeout. Each candidate's provider maximum above 30 seconds establishes at least one late provider call, not an exact hook deadline-miss count or a cause for each unfinished hook. The evaluator pre-recorded the 43,200-second cutoff, but it was not separately operator-approved as the charter requires. | Exact hook deadline-miss counts remain unknown and cutoff authority remains unproven; evidence closure is pending, not waived. Report timeout labels, hook incompletion, and mean/max separately. |
| Landing / hosted checks | [PR #71's exact-head run](https://github.com/lunarpulse/maos/actions/runs/47121749108) failed in the unchanged [Homebrew recipe audit](https://github.com/lunarpulse/maos/actions/runs/47121749108/job/144340229306); clean install succeeded after the tampered-signature canary, but strict audit emitted four `Move this expression outside the interpolation` findings. `release-ready` and `aggregate` remained red downstream. | External landing blocker; no CI waiver, packaging change, or merge in this epic. |

## Behavior verification

- All 29 focused public scorer tests passed. Offline reproof reproduced all four saved scores byte for byte and matched all eight canonical plan revisions. Earlier v3 compatibility is descriptive only.
- Four valid model/prompt conditions evaluated the same 120 independently reviewed synthetic cases at the fixed 30-second hook deadline. The loopback ledger reconciled all 960 attempts with the reports; no paid calls, warmups, or retries. The [measurement plan](tickets/story-run-a-matched-old-versus-revised-prompt-holdout-plan.md#verification) records metrics and provenance without any per-case data.
- Both revised prompts had zero observed false-ready cases; all conditions missed the joint quality threshold; revised 32B also missed the abstention gate. A missing-report control produced `inconclusive`, while the historical tool output for the real bundle was `no_go` with an empty eligible set. That arithmetic is not a waiver or full charter acceptance; missing proof and authority make evidence closure `inconclusive`. Neither disposition permits rollout.

## Previous-retro follow-through

No retrospective file was available for the preceding DSA runtime epic; no prior action items can be verified here.

## Action items

1. **Repository CI/packaging owner:** resolve the Homebrew audit independently, then obtain green discipline on the exact DSA PR head before merging. No packaging edits proposed in this branch.
2. **Evaluation owner:** resolve the missing deadline-miss evidence and cutoff authority for closure without treating hook incompletion as timeout. If a new evaluation is authorized, require a fresh holdout and record typed hook-timeout reasons and late-call counts. Before reusing the runner, exercise interrupted report writing and verify invalid-arm attempt reconciliation as well as cap handling.

## Decision records

2.6 contains the approved charter; 2.9 records the observed no-qualifying-condition arithmetic and no-rollout disposition, with evidence closure inconclusive. The historical `no_go` is not a waiver or full charter acceptance. No separate ADR was written or approval inferred for rollout.

## Acceptance verdict

**Rejected for unmet evidence and landing criteria.** The operating evidence disposition remains `inconclusive`, with no rollout. The offline scorer is reproducible on public fixtures, the private matched evidence is retained, and observed thresholds leave no qualifying condition. Exact hook deadline-miss counts were not retained, and separate operator approval of the pre-recorded 43,200-second cutoff is missing. The historical `no_go` arithmetic does not waive either gap or establish full charter acceptance. Hosted landing is **not** accepted and must stay blocked until green. No tested configuration is qualified or deployed.

## Open questions

Would a separately authorized evidence-policy change improve joint correctness on a new blind set without reintroducing false-ready routes? This experiment does not answer that. No configuration selection or additional evaluation is implied.

## Assumptions

Resolved “the epic” to `initiative-dsa/epic-evidence-quality` from the approved 2.6 charter and its dependencies. The autonomous completion request is not separate approval of the execution cutoff; no production authorization is inferred. The final scorer remains `built`, not landed. Action items do not approve expanded scope.
