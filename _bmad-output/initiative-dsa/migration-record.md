# DSA migration and evidence record

Imported into the BMad Method 7.1.0 repo store as a separate initiative. Sources were the merged DSA PRs, the workflow README and handoff, and retained operator-local evaluation reports. No source files or legacy tracker rows moved. The handoff records earlier stages and is not the authority for later live results. `initiative-maos` remains the existing default; select `initiative-dsa` explicitly to work on this board. No new implementation, deployment, model support, or spend was authorized during import.

## Closure crosswalk

| Ticket | Scope | Closure witness |
|---|---|---|
| 1.1 | Local topology and governed evidence handoff | [PR #25](https://github.com/lunarpulse/maos/pull/25), `de16fa0a`, dependency gate only (landed first); [PR #24](https://github.com/lunarpulse/maos/pull/24), `ea8c51b6`, topology runtime and the manifest scope-guard extension; [hosted proof](https://github.com/lunarpulse/maos/actions/runs/44618174893). |
| 1.2 | Baseline/candidate evaluation before activation | [PR #26](https://github.com/lunarpulse/maos/pull/26), `25536dec`; [CI](https://github.com/lunarpulse/maos/actions/runs/44904813136). |
| 1.3 | Bounded live comparison and replay scoring control | [PR #30](https://github.com/lunarpulse/maos/pull/30), `562ab03e`; five live CLI tests against a fake Ollama endpoint through the real driver; 12-case public replay control, not live-quality proof. |
| 1.4 | Inference call TTL covers the drain window | [PR #42](https://github.com/lunarpulse/maos/pull/42), `2398d248`; 65s delayed-response report with abstention, 160s fail-closed result; [post-merge `main` CI](https://github.com/lunarpulse/maos/actions/runs/46194360131), 124/124 jobs passed. |
| 1.5 | Repeatable call-token lifetime and drain regression | [PR #75](https://github.com/lunarpulse/maos/pull/75), `198962d5`; [discipline](https://github.com/lunarpulse/maos/actions/runs/50485829599) passed on head `f78a6422`. Fake-provider settled/unsettled CLI checks, exact minted-token assertions, and planted short-token/drain failures are recorded in the [plan](tickets/epic-governed-workflow-runtime/tickets/story-pin-the-call-token-lifetime-and-drain-bound-with-a-regressio-plan.md#operator-acceptance). Ticket and Epic 1 closed on the operator's explicit request on 2026-12-19. |
| 2.1 | README and first live Llama 8B reference | [PR #38](https://github.com/lunarpulse/maos/pull/38), `7735fe0b`; public 12-case development set. |
| 2.2 | Independent decision and exact artifact scores | [PR #40](https://github.com/lunarpulse/maos/pull/40), `600511d3`; format-2 and replay detail contract documented in the README. |
| 2.3 | Private v1 size comparison | Frozen 24 cases; 8B, 14B and 32B reports retained locally. |
| 2.4 | Private v2 post-fix 14B/32B comparison and error analysis | Frozen 24 new cases on the TTL-fixed build; report counters and quote receipt digests verified. |
| 2.5 | Private v3 revised prompt and evidence-sufficiency measure | Both reports match the frozen case hash and completed despite timeouts; prompt and sufficient-span rubric checksums were verified separately. |
| 2.6 | Invoice pilot acceptance charter | Operator-approved on 2026-12-03: [approved charter](tickets/epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter) with gates 0 of 60 false-ready, at least 108 of 120 joint, at most 6 of 120 abstentions. |
| 2.7 | Reproducible private scorer | [PR #72](https://github.com/lunarpulse/maos/pull/72), merge `2e412d4b`; [hosted discipline](https://github.com/lunarpulse/maos/actions/runs/48530826110) passed on head `f62a7c78`. |
| 2.8 | Matched old/revised prompt holdout (v5) | Four verified v5 Qwen 2.5 reports with independent score reproduction; see the [2.8 record](tickets/epic-evidence-quality/tickets/story-run-a-matched-old-versus-revised-prompt-holdout-plan.md#verification). |
| 2.9 | Go or no-go decision | v5 Qwen 2.5 result is `no_go`, no rollout ([PR #72](https://github.com/lunarpulse/maos/pull/72)); [decision](tickets/epic-evidence-quality/tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md#decision--no-go). |
| 3.1 | Charter amendment and go decision | [Amendment and decision](tickets/epic-supervised-pilot-qualification/tickets/story-record-the-charter-amendment-and-go-decision.md#decision--go-eligibility), commit `a0b7a1b9`: `claude-haiku-5-5` with the revised prompt passed all three gates on two valid reports (117 and 119 of 120 joint, 0 of 60 false-ready, 0 abstentions); the old prompt is not eligible. Scorer rerun byte-identical and bundle checksums verified on 2026-12-20. |
| 3.2 | Pilot catalog bound to the qualified prompt and model | [PR #77](https://github.com/lunarpulse/maos/pull/77), merge `81785627`; [discipline](https://github.com/lunarpulse/maos/actions/runs/50508922354) passed on head `23ba4dd8`; binding test 4 of 4. |

`done` means the specific implementation or experiment above completed; it does not mean a model passed an operating threshold. Local experiments did not add Qwen pins to the supported allowlist on `main`. The PR #42 rerun's only root failure was a cargo-deny process crash independent of the TTL change; the later `main` run passed.

## Private evaluations

Candidate results only. Denominators are scheduled cases; mean is per inference call, including late calls. Exact evidence checks both the boolean and the labeled quote. Sufficiency in v3 requires the correct boolean and a verbatim contiguous quote containing at least one pre-registered decisive span. A completed run can have the right decision and insufficient evidence. In the baseline, `request_order` intentionally differs from the candidate label `hold_for_procurement` for missing-order cases.

| Set / model | Decision | Exact evidence | Sufficient evidence | Mean call | Abstentions |
|---|---:|---:|---:|---:|---:|
| v1 / Llama 3.1 8B | 21/24 | 10/24 | Not scored | 3.6s | 0 |
| v1 / Qwen 2.5 14B | 22/24 | 12/24 | Not scored | 6.9s | 0 |
| v1 / Qwen 2.5 32B | 21/24 | 17/24 | Not scored | 15.9s | 0 |
| v2 / Qwen 2.5 14B | 23/24 | 3/24 | Not pre-registered | 6.0s | 0 |
| v2 / Qwen 2.5 32B | 23/24 | 16/24 | Not pre-registered | 15.6s | 0 |
| v3 / Qwen 2.5 14B | 18/24 | 12/24 | 17/24 | 19.3s | 1 |
| v3 / Qwen 2.5 32B | 18/24 | 16/24 | 17/24 | 26.4s | 6 |

- v1: a 32B baseline call around 60.5s exposed the original TTL failure; a later run produced a report. Candidate numbers above do not imply no baseline timeouts.
- v2: the candidates shared one wrong decision. In the retrospective review of eight 32B exact misses, five shorter quotes were judged adequate and three were not. This was not a pre-registered v2 sufficiency score. Case-level analysis stays in local custody.
- v3: the prompt bound issuance to this invoice's charges and cutoff; the rubric was frozen before either model ran. On the candidate, 32B returned 18 correct decisions and six timeouts; 14B returned 18 correct decisions, five wrong decisions, and one timeout. Each model used 48 actual calls across baseline and candidate; no governance abort. The old prompt was not run on v3, so do not attribute the differences across sets to the revised prompt alone.
- v3 provenance limit: the retained reports identify the case hash and plan revisions, but not the prompt or rubric hash. The separately verified checksum manifest does not bind either input to the recorded plan revisions.
- Custody (operator-local; no contents imported): `/mnt/build/dsa-eval-private/unseen-v1.json` and `report-unseen-v1-{8b,14b,32b}.json`; `/mnt/build/dsa-eval-private/unseen-v2.Pe5WR2/`; `/mnt/build/dsa-eval-private/unseen-v3.1KQMHu/`. Earlier Ollama runtimes, weights, and measurement sandboxes were cleaned up. These sets have been examined and are no longer fresh holdouts.

## Next work

The initiative is closed (2026-12-20); no DSA ticket remains. Work that would continue it needs a new operator decision and its own initiative or epic: a newly sealed holdout, real-data pilot use, a change to the compare-only rule, or model support on the allowlist. The open operator item is the USD 50 spend check, listed in the [Epic 3 retrospective](tickets/epic-supervised-pilot-qualification/epic-supervised-pilot-qualification-retrospective.md#follow-up-2026-12-20). The README pilot procedure was dry-run once on 2026-12-20; the result is in the same retrospective.
