---
title: "Run a matched old-versus-revised prompt holdout"
type: chore
ticket: 8
created: 2026-12-03
status: done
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

- [x] Independently review and freeze 120 new excerpts, 15 per gold class in each of four strata.
- [x] Record binary, local pin diff, quantization, prompt, and environment provenance in operator-local evidence.
- [x] Execute each arm once and verify the raw reports, attempt ledger, preserved plans, and scores.
- [x] Retain the private proof; transient inference runtime and byproducts are not evidence.

## Design Notes

The operator authorized a fresh v5 measurement with a 12-hour maximum, 960 attempts, and no paid inference. Arm order was old-14b, revised-32b, old-32b, revised-14b; the four arms took approximately 4.41 hours in total. Measurement commit: `35b5d9215fffe9fd0dac748cf72897fbdc9b3490`, with only a temporary model allowlist diff. The approved hook deadline remains 30 seconds. Fixed order and single-machine timing limit latency interpretation.

## Implementation Notes

Four valid reports cover 240 attempts per arm, 960 total. The verified v5 bundle is in operator-local custody at `/mnt/build/dsa-eval-private/unseen-v5.yD1O1I`; its aggregate SHA-256 is `1732372287b814fa65129ff01385467cce7df3cdfaf874cb815b357576ce7b1c` and case SHA-256 is `1c69e0c634600c85b71d5519d816b380e381df4032c8287452f77902a4b61983`. Private cases, reports, and rubric stay outside Git; transient runtime and byproducts are not evidence.

Cleanup verified: `cargo-clean-safe` retired dedicated `/mnt/build/cargo-maos-dsa` (89,361 files, 20.5 GiB logical); `/mnt/build/dsa-v5.vmGvas`, including Ollama weights, binaries, and run homes, was removed; no DSA Ollama process remained. The 1.8 MiB bundle was retained and its frozen checksums passed after cleanup.

## Review Triage Log

- All four v5 scores were independently reproduced byte for byte, and eight plan revisions match.
- Four valid reports and confirmed operator authorization resolve the prior v4 proof and authority gaps for v5; they do not change the historical v4 witness.

## Verification

- Before inference, verify sealed inputs, runner and model pins; exercise local counter/proxy and invalid-bundle paths without live inference.
- After inference, verify exact report/score/plan hashes, attempt totals, and paired summary. Compare candidate conditions only against the approved gates and report absence of eligible settings if warranted.

| Candidate condition | Decision / 120 | Exact / 120 | Sufficient / 120 | Joint / 120 | False-ready / 60 | Abstained / 120 | Typed hook deadlines, candidate / baseline | Mean / max latency |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Old prompt, 14B | 98 | 36 | 50 | 50 | 19 | 2 | 0 / 0 | 9.71 / 18.19 s |
| Revised prompt, 32B | 108 | 5 | 95 | 95 | 0 | 11 | 11 / 21 | 22.56 / 39.49 s |
| Old prompt, 32B | 93 | 12 | 78 | 78 | 24 | 2 | 1 / 2 | 20.20 / 30.06 s |
| Revised prompt, 14B | 100 | 8 | 89 | 89 | 0 | 3 | 0 / 0 | 12.89 / 25.36 s |

On matched cases, prompt revision gained joint success on 46 cases and lost it on seven at 14B, and gained it on 20 and lost it on three at 32B. Candidate completed/wrong/insufficient counts in arm order were 118/20/68, 109/1/14, 118/25/40, and 117/17/28; input/output token totals were 22,030/3,525, 36,430/4,950, 22,030/4,257, and 36,430/4,840. The retained aggregate also holds the paired model contrasts.

Explicit provider timeout and broad hook incomplete counts were both zero in every candidate arm. Per-provider late-call counts are unknown and distinct from exact typed hook deadline misses; they are not a charter gate. The [decision](story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md#decision--no-go) is `no_go`, with no eligible settings or rollout.

**Historical v4 witness, unchanged:** Four valid 240-attempt arms, old-14B/revised-32B/old-32B/revised-14B, used Ollama 0.13.0, Q4_K_M, CPU affinity 0–15 and MAOS `2398d24849a71d8f32d4c0790fe5c7b7d6011c18` with experimental local pin table; fresh processes and cold starts were included without inference warm-up or OS page-cache flushing. Candidate decision counts were 102/113/105/109, exact 26/14/14/19, sufficient and joint 34/83/64/79, false-ready 17/0/12/0, abstentions 1/7/3/1, and mean/max seconds 11.49/31.79, 22.37/37.64, 20.05/33.81, 15.23/30.71. All abstentions were broad `hook did not complete`, none explicit `inference timeout`; exact hook deadline misses were not retained. Candidate input/output token usage was 21,502/3,377; 35,902/4,403; 21,502/3,893; 35,902/4,391; revised paired joint gains/losses were 48/3 at 14B and 20/1 at 32B. Case SHA-256 `c65bd259788f3f80af44a80f4a6271de8b8b4303e93ac9d98ac88eaa57c55132`; aggregate SHA-256 `772c903d167ca3e73656eccf330f5ac4e513a49ee45dabff001938b094297018`. The preserved proof includes paired counts, usage and stratum uncertainty; a missing-report control returned `inconclusive`. The 43,200-second cutoff was recorded before inference but lacked separate operator approval; v4's unknown deadline counts and missing approval remain historical gaps, not waived by v5.

## Auto Run Result

Status: done

Approved v5 remeasurement produced four valid reports and independently reproduced scores. The result is `no_go`: no settings are eligible and no rollout is authorized. The evidence landed in [PR #72](https://github.com/lunarpulse/maos/pull/72) after exact-head hosted discipline passed.
