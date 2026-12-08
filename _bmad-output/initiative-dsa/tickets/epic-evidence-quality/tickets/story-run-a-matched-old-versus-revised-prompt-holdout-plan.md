---
title: "Run a matched old-versus-revised prompt holdout"
type: chore
ticket: 8
created: 2026-12-03
status: built
baseline_revision: 69020c1bedf0945e42b65b193de7ef116aa9989b
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [independent-labels, runner-budget, paired-ledger]
review_loop_iteration: 1
followup_review_recommended: false
context:
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-run-a-matched-old-versus-revised-prompt-holdout.md
warnings: []
deferred: []
---

<intent-contract>

## Intent

Measure the effect of old versus revised prompts at 14B and 32B on the same independently reviewed, frozen 120 cases, using the approved deadline and scoring rules. Keep any report, case, or rubric contents in operator-local custody.

## Boundaries & Constraints

Always: one repeat; two plans; CPU only; loopback Ollama; no paid endpoint, retries, or inference warm-up; 240 attempts maximum per arm and 960 aggregate, accounting for invalid arms. Eligibility requires four valid joined reports. Never: edit supported model pins, reroute the active workflow, approve payments, or claim a production quality floor.

</intent-contract>

## Code Map

- `examples/workflows/score_invoice_evidence.py`: offline receipt scoring from 2.7; report/manifest linkage and separate exact and sufficient evidence.
- Operator-local holdout tools: corpus seal, guarded Ollama attempt ledger and driver, paired result summarizer. Retain only private evidence needed to repeat scoring and verify the paired run, not model blobs or MAOS data homes.

## Tasks & Acceptance

- [x] Independently review and freeze 120 new excerpts, 15 per gold class in each of four strata; six review corrections resolved before sealing.
- [x] Record binary, local pin diff, quantization, prompt, and environment provenance.
- [x] Execute each arm once and verify the raw reports, attempt ledger, preserved plans, and scores.
- [x] Retain the private proof and remove temporary inference services, weights, and runtime homes.

## Design Notes

Recorded arm order: old-14b, revised-32b, old-32b, revised-14b. Fresh Ollama process per arm; no inference warm-up, with cold starts included and no attempt to flush shared OS page cache. Ollama 0.13.0 with verified Q4_K_M model manifests, isolated CPU affinity 0–15, and MAOS `2398d24849a71d8f32d4c0790fe5c7b7d6011c18` plus the experimental local pin table only. The evaluator recorded the 43,200-second local execution cutoff before inference; it was not separately operator-approved as required by the charter. The general autonomous completion request does not establish that approval. The cutoff is not a pilot threshold. The approved hook deadline stays 30 seconds and the token TTL 150 seconds.

## Implementation Notes

All four comparisons produced valid reports. The loopback ledger contains 240 actual provider attempts per condition (120 baseline and 120 candidate), all 960 authorized attempts, with no paid calls, retries, or warm-up inference. Case-level evidence and the reproducibility tools are in operator-local custody, not in the ticket tree.

## Review Triage Log

- Independent case authors were followed by a separate 120-row semantic review; all six reported issues were corrected and separately re-reviewed before freezing hashes.
- Runner review identified budget-thread synchronization, listener ownership, scoring within the global cutoff, and source-to-binary receipt linkage. The operator's build receipt is not independently signed.
- Paired analysis review checked incomplete evidence and exact-bound endpoints.

## Verification

- Before inference, verify sealed inputs, runner and model pins; exercise local counter/proxy and invalid-bundle paths without live inference.
- After inference, verify exact report/score/plan hashes, attempt totals, and paired summary. Compare candidate conditions only against the approved gates and report absence of eligible settings if warranted.

The 12-way concurrent proxy check admitted exactly 4 requests at a test cap of 4; the other 8 were refused. Offline verification checked all four bundles against the frozen cases and rubric, exact catalog prompts, eight canonical plan revisions, sufficiency scorer, and ledger. The pinned and final scorers independently reproduced all four saved score outputs byte for byte.

| Candidate condition | Correct decision / 120 | Exact / 120 | Sufficient / 120 | Joint / 120 | False-ready / 60 | Abstained / 120 | Mean / max latency |
|---|---:|---:|---:|---:|---:|---:|---:|
| Old prompt, 14B | 102 | 26 | 34 | 34 | 17 | 1 | 11.49 / 31.79 s |
| Revised prompt, 32B | 113 | 14 | 83 | 83 | 0 | 7 | 22.37 / 37.64 s |
| Old prompt, 32B | 105 | 14 | 64 | 64 | 12 | 3 | 20.05 / 33.81 s |
| Revised prompt, 14B | 109 | 19 | 79 | 79 | 0 | 1 | 15.23 / 30.71 s |

The candidate reports classified all abstentions as `hook did not complete`, and none as explicit `inference timeout`. Hook incompletion is broader than timeout and cannot establish a timeout count. Exact hook deadline-miss counts were not retained and remain unknown; maxima show at least one settled provider call over 30 seconds in every candidate arm, not how many hooks missed their deadline. Candidate usage (input/output tokens) in run order: 21,502/3,377; 35,902/4,403; 21,502/3,893; 35,902/4,391. On paired joint outcomes, the revised prompt gained 48 and lost 3 cases at 14B; at 32B it gained 20 and lost 1. Keep the fixed-order, single-machine timing limitation separate from the paired case-level score comparison.

The operator-local proof stores both plans' scheduled, complete, decision, exact, sufficient and abstention counts and usage. Decision errors and insufficient evidence among completed runs can be derived by subtracting correct and sufficient counts from the completed counts, respectively. Removing a preserved report from a test copy produced `inconclusive`, not `no_go`. Case SHA-256: `c65bd259788f3f80af44a80f4a6271de8b8b4303e93ac9d98ac88eaa57c55132`; retained `aggregate.json`: `772c903d167ca3e73656eccf330f5ac4e513a49ee45dabff001938b094297018`. The aggregate retains paired counts, usage, and uncertainty by stratum. Scratch Ollama runtime and weights, transient audit homes, and test services were removed (28 GiB total); 1.8 MiB of private evidence remains in local custody.

## Auto Run Result

Status: built

Four matched reports were produced, but evidence closure remains pending: exact hook deadline-miss counts are unknown and separate operator approval of the pre-recorded cutoff is missing. No automatic model eligibility or rollout. See the [2.9 disposition](story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md#decision--no-go).
