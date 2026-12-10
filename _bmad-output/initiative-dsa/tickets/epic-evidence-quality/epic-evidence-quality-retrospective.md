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
| 2.8 | Built; evidence complete | [Four-arm measurement](tickets/story-run-a-matched-old-versus-revised-prompt-holdout-plan.md); authorized v5, measurement commit `35b5d9215fffe9fd0dac748cf72897fbdc9b3490` plus only the temporary model allowlist diff. Four valid reports retain typed hook deadline counts; independent reproduction matched all four scores and eight plan revisions. |
| 2.9 | Built; no rollout | [Operating disposition](tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md); v5 yields `no_go` with no eligible settings. |

The runtime epic is out of scope. Imported tickets did not carry per-plan Git baselines; use their crosswalk rather than fabricate a shared range. 2.6 landed; 2.7–2.9 remain built until PR #72 lands.

## Findings

| View / lens | Finding and evidence | Disposition |
|---|---|---|
| Contract / adversarial | Receipt replay across plans and undercounted inference calls could pass the initial scorer. | Fixed in `d0dfab4c`; score reproduction showed no result changes. |
| Experiment / edge-case hunter | A stale score could outlive its missing report; model/prompt mislabeling, a disabled verifier, or 30 instead of 15 as the stratum false-ready denominator could distort interpretation. | Fixed in retained offline verification and summary. Missing-report and optimized execution checks refused invalid evidence. The exact run did not enter the experimental runner's write-failure path; its invalid-arm accounting on that path is not certified by this execution. |
| Tests / verification-gap | Tests didn't isolate group-ID collisions, ordered abstention flags, refusal diagnostics, or settled late latency; SHA checks alone did not reproduce the scoring. | Tightened public fixtures and independently reproduced all scores against the original artifacts. |
| Measurement / acceptance | In historical v4, `hook did not complete` is broader than a specific timeout; candidate provider maxima above 30 seconds showed late calls but not exact hook deadline misses. The evaluator pre-recorded the 43,200-second cutoff without separate operator approval. | Those v4 proof and authority limits remain historical. The operator authorized fresh v5 with a 12-hour maximum, 960 attempts, and no paid inference; four valid v5 reports retain typed hook deadline misses. Per-provider late-call counts remain unknown and are distinct from hook misses; they are not a charter gate. |
| Landing / hosted checks | PR #71's [historical failure](https://github.com/lunarpulse/maos/actions/runs/47976347227) exposed unchanged Homebrew strict audit and RustSec failures. Upstream fixed both; [exact-head discipline](https://github.com/lunarpulse/maos/actions/runs/48351842301) passed and #71 merged at `70531df1a7130ba3e82fa677328b8cd30f1d86cb`. | PR #72 now targets `main` and still requires green exact-head hosted CI. |
| Landing / local pre-push | `xtask prepush --json` on the v5 delivery tree passed 47 checks, skipped five, and failed `scoped-nextest` (exit 100, including `spawned_scope_17_3c` and `wasm_skill_authoring_20_8`). The delegated systemd harness could not start on this container, which mounts cgroup v2 read-only. | The operator approved exact-head hosted CI as a substitute for local pre-push for PR #72 only. No test or hosted gate is waived. |

## Behavior verification

- The final offline scorer passed 30 focused public tests; `workflow_live_cli` passed all seven tests for the measurement code. Offline reproof reproduced all four v5 scores byte for byte and matched all eight canonical plan revisions. Earlier v3 compatibility is descriptive only.
- The verified private v5 bundle has aggregate SHA `1732372287b814fa65129ff01385467cce7df3cdfaf874cb815b357576ce7b1c` and case SHA `1c69e0c634600c85b71d5519d816b380e381df4032c8287452f77902a4b61983`. Four valid 240-attempt arms used 960 attempts in total and approximately 4.41 hours of arm wall time. No private case text is published here.
- In candidate order old14, revised32, old32, revised14, decision correctness was 98, 108, 93, 100; exact match 36, 5, 12, 8; sufficient/joint 50, 95, 78, 89; false-ready 19, 0, 24, 0; abstained 2, 11, 2, 3. Typed candidate hook deadline misses were 0, 11, 1, 0; baseline typed misses were 0, 21, 2, 0. Candidate explicit provider timeout and broad hook incompletion were zero in all four arms. Mean seconds were 9.71, 22.56, 20.20, 12.89; maxima were 18.19, 39.49, 30.06, 25.36.
- The v5 evidence supports `no_go` with an empty eligible set and no rollout. This is an operating decision, not acceptance of the unlanded epic closure gates. The v4 missing-report control and `inconclusive` evidence limits remain historical; v5 does not retroactively repair v4.

## Previous-retro follow-through

No retrospective file was available for the preceding DSA runtime epic; no prior action items can be verified here.

## Action items

1. **Landing owner:** obtain green exact-head hosted discipline on PR #72 before merging. Local pre-push substitution is limited to this PR; no hosted gate is waived.
2. **Evaluation owner:** preserve the distinction between typed hook deadline misses, broad hook incompletion, and unknown per-provider late-call counts. Before reusing the runner in any separately authorized evaluation, exercise interrupted report writing and verify invalid-arm attempt reconciliation as well as cap handling; no additional inference is authorized here.

## Decision records

2.6 contains the approved charter; 2.9 records the v5 `no_go`, no eligible settings, and no-rollout disposition. The operator's fresh v5 authorization and four valid reports resolve the prior v4 gaps for v5 only. No separate ADR was written or approval inferred for rollout.

## Acceptance verdict

**Rejected pending PR #72 landing.** The authorized v5 measurement and reproduced scores establish a `no_go` operating decision, with no eligible settings and no rollout. This is separate from epic acceptance: 2.7–2.9 are built but unlanded. The v4 deadline-count and cutoff-approval gaps remain historical, not v5 blockers. No tested configuration is qualified or deployed.

## Open questions

Would a separately authorized evidence-policy change improve joint correctness on a new blind set without reintroducing false-ready routes? This experiment does not answer that. No configuration selection or additional evaluation is implied.

## Assumptions

Resolved “the epic” to `initiative-dsa/epic-evidence-quality` from the approved 2.6 charter and its dependencies. The operator authorized fresh v5 execution and separately approved PR #72's local pre-push substitution, not production rollout. Action items do not approve expanded scope.
