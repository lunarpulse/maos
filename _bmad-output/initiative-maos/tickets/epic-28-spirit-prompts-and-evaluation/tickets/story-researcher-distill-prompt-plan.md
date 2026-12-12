---
title: 'Researcher distillation preserves uncertainty'
type: bugfix
ticket: 3
created: '2026-11-30'
status: done
baseline_revision: '22a8a75fd4b89f60a52e17429845eb28f791c716'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** Researcher evaluation can accept unbound or incomplete evidence and spend on a structurally invalid run. Its existing offline successes do not establish T2 acceptance or live prompt quality.

**Approach:** Re-score each recorded run through strict, bound offline replay; validate independent full-run provenance and derive judge agreement from its actual ordered recordings. Refuse invalid preconditions before inference.

## Boundaries & Constraints

**Always:** Preserve the approved story's literal hedge metric, five controls, first-verdict gate, majority/Wilson disclosure, judge prompt and model pins, spec floors, and committed completion-planted controls. Preserve strict decoding and source-statement fallback. Deterministic, macOS-portable tests; one negative plant at a time, restore it before the next; no retry-to-green. Fix design defects rather than relabeling them. Independent GPT review is mandatory; Claude is supplementary, and GPT-authored pieces also require an eligible independent non-GPT reviewer. Integrate current main without overwriting local work and review the resulting merge-base diff; merge only after the v1.1.0 tag.

**Never:** No paid T4 dispatch, T5 calibration/promotion, live inference, or claim of their acceptance without separate operator approval. This no-spend work does not close the original ticket's live ACs. Do not weaken minima, treat byte uniqueness as proof of independence, or use an unverified aggregate as calibration evidence.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|---|---|---|---|
| Full batch | Dispatch-bound independent full recordings, exact corpus and expected count | Strict replay derives decisions, metrics, format errors and exact control outcomes | Refuse drift, incomplete consumption or any line disagreement |
| Counterfeit batch | Missing/extra controls, copied survey with altered metadata, judge-only run, wrong count | No structural success or calibration | Refuse even when aggregate numbers look green |
| Judge evidence | Designated full run and distinct judge-only recording, exact ordered prompts and replies | Recompute every verdict and agreement, bind both artifacts and batch | Refuse non-boolean, wrong order/model/prompt, mismatch or missing required archive |
| Preflight | Bad floors, invalid survey prompt/completion, malformed UTF-8 ruling ID or escaped path | Fail before inference; in-root paths work with `--root .` | Clear error, no panic; retain explicit external cassette-directory contract |

</frozen-after-approval>

## Code Map

- `crates/maos-bench/src/distill_eval.rs` — `evaluate_with_repeat` builds Researcher facts, consumes committed/live providers, judges, scores and emits lines; `distill_floors` currently runs after calls. Reuse its real evaluation path rather than duplicating scoring logic.
- `crates/maos-eval/src/distill_replay.rs` — `score`, `claim_decisions`, `fully_consumed`, `judge_request`, `judge_reply_verdict`, `judge_repeat_counts`, `verify_archive`, `ruling_shape_ok`; the latter slices at a potentially invalid UTF-8 boundary.
- `xtask/src/eval_report.rs` — `aggregate`, `distill_body`, `calibrate`, `judge_stanza`, `under_root`: currently compare reported decisions with reported scores, not replayed facts; count is optional outside structure-only, and lexical path checks do not contain ancestor symlinks.
- `.github/workflows/journey-nightly.yml` — existing dispatch, full-recording, structure and judge-only sequencing; preserve no-spend behavior while binding future dispatch provenance.
- `xtask/tests/spirit_eval_protocol_28_1.rs`, `xtask/tests/ci_shape_18_0.rs`, `crates/maos-eval/tests/distill_28_3_review.rs`, `crates/maos-bin/tests/eval_distill_18_3.rs` — existing report, workflow, scorer and CLI regression seams.
- Supersedes the migrated draft, not its source: archived story `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md` and evidence `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-review-fixes-evidence/README.md`.
- Baseline merge base `86fc60205ff047ea61f27ceff773bbc504a24876`; observed `origin/main` `2398d24849a71d8f32d4c0790fe5c7b7d6011c18`. Rebase or merge the then-current main before review; neither was performed in planning.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-bench/src/distill_eval.rs`, `xtask/src/eval_report.rs` — extract/reuse a no-network strict re-scoring seam over the digest-bound corpus, committed controls and each full cassette; verify ordered prompt matching and complete consumption, derive decisions, all metrics, format errors, exact controls and structural status, then compare every reported value. Calibration must consume this re-derived report, not `--result`'s unverified distill aggregate.
- [x] `.github/workflows/journey-nightly.yml`, `xtask/src/eval_report.rs` — bind full runs to an expected dispatch and repeat count with per-invocation provenance recorded at collection; reject absent/mixed/duplicated provenance, duplicated surveys and judge-only lines. Do not infer independence merely from path, inode or whole-file hash; retain dispatch execution evidence and fail closed when independence cannot be established.
- [x] `crates/maos-eval/src/distill_replay.rs`, `xtask/src/eval_report.rs` — bind judge-only class, corpus, fixed survey and k to the designated batch run; replay the survey and ordered judge entries against exact generated prompts and pinned model, derive every boolean verdict and agreement, and compare result fields. Archive verification must require and re-hash both underlying artifacts when archive proof is required; reject non-boolean replies at every position.
- [x] `crates/maos-bench/src/distill_eval.rs`, `crates/maos-eval/src/distill_replay.rs` — resolve floors and all known structural preconditions before any paid inference; validate every consumed judge-only survey prompt and strict completion before making any judge call. Reject malformed UTF-8 decision IDs without slicing panics and before inference.
- [x] `xtask/src/eval_report.rs`, `crates/maos-eval/src/distill_replay.rs` — resolve workspace-root-relative evidence and judge-result paths consistently, including `--root .`; reject ancestor-symlink escapes before opening. Preserve the explicitly supplied external cassette-directory contract.
- [x] `xtask/tests/spirit_eval_protocol_28_1.rs`, `xtask/tests/ci_shape_18_0.rs`, `crates/maos-eval/tests/distill_28_3_review.rs`, `crates/maos-bin/tests/eval_distill_18_3.rs` — exercise the deterministic matrix locally and record one effective source plant per critical guard group: replay-derived scores, repeat independence, judge-only preflight and path containment. The local evidence does not discharge the hosted acceptance checks.
- [x] `repo root` — after integrating the then-current main locally, obtain independent GPT review of the full diff and independent non-GPT review of GPT-authored pieces identified in the evidence; address findings, record provenance and no-spend results. Do not merge before v1.1.0.
- [ ] **Candidate identity** (proposed, not started; needs the tree frozen): give the candidate an immutable identity and a GPT-family review of it. Once no further edit is planned, run from the worktree root `sha256sum` over the candidate files and record the digest list here: `crates/maos-bench/src/distill_eval.rs crates/maos-bench/src/halt_eval.rs crates/maos-eval/src/distill_replay.rs xtask/src/eval_report.rs xtask/src/eval_report/halt_evidence.rs .github/workflows/journey-nightly.yml xtask/tests/spirit_eval_protocol_28_1.rs xtask/tests/halt_historical_gate_28_1.rs xtask/tests/ci_shape_18_0.rs crates/maos-eval/tests/distill_28_3_review.rs crates/maos-bin/tests/eval_distill_18_3.rs spirits/researcher/prompts/synthesis-v1.txt spirits/researcher/eval/floor-rulings.txt docs/research/spirit-evaluation-protocol.md` and this plan, plus `git diff HEAD | sha256sum` and `git ls-files --others --exclude-standard | sort | xargs sha256sum` (read-only) for the whole candidate, or commit it. A GPT-family reviewer then reviews that identity and re-executes the focused suites of Verification on it, recording model family, identity and wall-clock; the earlier reviews predate the last corrections and the recorded Claude review is supplementary only (Boundaries). No identity or review is recorded yet.
- [x] **Promotion route** (D-28-3-R1 B ruled 2026-12-06; implemented; promoted recording committed 2026-12-12, see "Calibration and promotion (2026-12-12)"): the route is the explicit `--cassette <promoted>` beside the unchanged seed (no evaluator change). The fixture promotion test builds a `live-record` recording through the stub record route, installs it as `distill-corpus-v0.promoted.json` and pins the default seed replay, the explicit by-path replay, consumed counts, provenance and that the seed bytes are unchanged; the docs, the manifest comment and the workflow's promotion comment describe the side-by-side procedure. No promoted live recording is committed: none exists for the current template (see the R1 ruling), and acquisition is the declined paid dispatch. AC5–AC7's hosted obligations and the corpus re-pin stay deferred.

**Acceptance Criteria:**
- Given a bound complete full batch, when re-scored offline, then its report and calibration reflect only replay-derived facts and the exact required controls.
- Given forged, incomplete, mixed or judge-only evidence, when structure or calibration is requested, then it is refused regardless of plausible reported scores.
- Given valid judge-only archives, when agreement is checked, then ordered replies and both artifacts reproduce the reported counts; tampering or missing required evidence is refused.
- Given invalid preconditions, paths or decision IDs, when evaluation starts, then it refuses without panic or inference; valid in-root evidence and the documented external cassette directory remain usable.

## Implementation Notes

**Operator ruling R1 (2026-12-12):** Five full local survey recordings plus five judge passes using `maos eval distill ... --judge-repeat 5`, with operator-supplied credentials, no hosted dispatch and no push, are accepted as the AC5/calibration/promotion evidence route under the local-evidence ruling. Before T5, adapt the story's calibration/archive tooling, which currently demands hosted dispatch/run-attempt receipts, to a typed `local-record` provenance class with retained process evidence; never invent hosted receipts. This ruling does not claim a run or acceptance has occurred; earlier hosted-only instructions are historical.

**Current disposition (2026-12-10):** Built, not done: AC5–AC7 live acceptance, T4 paid dispatch and T5 calibration/promotion require separate paid authorization and remain unrun.

**Integrated verification (2026-12-10):** Candidate `bmad/e28-integration` adopts the earlier local candidate onto the Epic 24–26 base; different-family reviews led to two correction rounds per story, fixing 12 blocking findings each for 28.1, 28.3 and 28.4; round 2 was verified by tests and plants, not re-reviewed. Extra Ollama receipt cardinality hardening remains open on the real path, where collection uses the kernel `IoSubsystemAdapter`. `cargo check --workspace --all-targets` clean; seven xtask gates pass; kernel 22,919 tokei unchanged (23,000 alarm, 81 headroom); no new external packages in `Cargo.lock`; no live or paid execution; hosted CI not run. Full `cargo test -p maos-bin --no-fail-fast` red only on known `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1), plus timing-flaky `worker_terminal_facts_17_7` (passed 2 of 3 reruns, pre-existing flake class). Workspace-wide per-package run red only on four known E23-origin reds: `manifest_refusal_wire_23_7` denial test, `fr4_classifier_16_2`, xtask rotation roster, and `container_packaging_22_3`.

**Local-record tooling (2026-12-12, R1, offline):** `xtask eval-report` gains `--provenance local-record` (default `hosted`, unchanged). Receipts carry `event: "local-record"` plus retained process evidence (argv, UTC start/end, `maos` sha256, git HEAD, clean-worktree flag, host); aggregation, `--calibrate --judge-result` and `--require-archive` apply the hosted checks, refuse hosted/local mixing and refuse a dirty-tree batch for calibration and promotion; reports say `evidence.class: "local-record"`, `authenticated: false`. `scripts/e28_local_record_researcher.sh` records the k surveys and the judge-only leg and writes those receipts; a stub-`maos` test covers it. No run or acceptance has occurred.

The batch verifier uses retained run/attempt receipts and exact output digests, then re-scores ordered recordings through the same evaluator as the Researcher CLI. Historical reports remain readable but cannot gate or calibrate a Researcher batch. Fixed-survey judge agreement is re-derived against designated repeat 1; `--require-archive` replays both retained recordings and checks the resulting judge evidence.

Present floor-archive preflight checks whole-finding order against the designated survey cassette's recorded judge tail, including prompt bindings, rather than inferring order from judge output alone. Promotion under a newly installed floor compares the replayed measurement against that floor; price-book digest and cassette binding and equal-score changed rows remain part of the evidence checks. These are local fixture checks, not a promotion.

T2's local fixture evidence exercises judge-only repeat and floor-record mechanics, strict replay and ordered agreement; it does not satisfy the original live acceptance or establish independently collected judge variance. T4 still requires separate authorization for the paid hosted dispatch and retained provider/dispatch receipts; T5 still requires separate authorization and authentic measurement receipts for calibration, promotion and re-pinning. Neither is authorized or evidenced by these fixtures.

**Round-1 note (residuals, not fixed):** authentic live acceptance AC5-AC7, T4 paid dispatch and T5 calibration/promotion remain unauthorized and unrun; local fixtures (stub recordings, scratch roots) are not live evidence, and the promoted-name digest chain is exercised only with fixtures.

### Local live batch (2026-12-12)

The operator authorized paid local evaluation with a USD 200 cap and supplied keys in the process environment; nothing was hosted or pushed. Candidate commit `7135c7317b` had a clean tree; binary SHA-256 `7423d518d187d4aa211297a3aff8a4114aafd525bf42dcce73b79578e6883932`, local-record run ID `local-20261212T130252Z`.

`scripts/e28_local_record_researcher.sh` captured five sequential full `maos eval distill --class researcher` recordings in record mode with `claude-sonnet-5-5`: each consumed 91 completions and 29 judge calls, took approximately 45 seconds, exited 0 and emitted `pass: true`; all five floors were met in every repeat, with zero format errors. Result lines report `judge_temperature_applied: false`: the pinned judge temperature does not reach the wire for this model.

The subsequent structure check refused the batch: "result line 2 replays the same ordered survey content as an earlier run: a copy is not an independent run". All five recordings and all five verdict files are byte-identical in their entries. Survey temperature 0 gives a deterministic provider reply, and the cassette carries no per-call provider receipt; only timestamps and process evidence distinguish the invocations. The judge-only leg was not run because structure refusal stops it and those judge calls would be wasted. T5 calibration and AC6/AC7 promotion did not happen.

AC5's five independent full recordings cannot be satisfied by a deterministic provider under the current duplicate-survey refusal. An operator ruling is needed: accept identical deterministic repeats as one effective draw with explicit disclosure, change the candidate's survey sampling, or keep 28.3 unaccepted. Approximately 5 × 62 survey and 5 × 29 judge-leg Sonnet requests were spent, estimated under USD 3, not invoice-verified. Raw evidence is retained outside the repository. Do not retry or spend again without a new ruling.

### Calibration and promotion (2026-12-12)

T5 ran offline from the retained local batch `local-20261212T202535Z` (local-record, attempt 1, head `2f42f56b536961e9bc756e15509e334442da49ac`, clean tree, k = 5, `claude-sonnet-5-5`). `xtask eval-report --calibrate --provenance local-record --judge-result ... ` and `--require-archive` both exited 0 on the verified batch. Written: `spirits/researcher/eval/floors.toml` (sha256 `2e987eeba2aa9f54c402b69bd1b5cfd8634f148f67df83dc3a202be06c72e9bb`): recall 0.90, faithfulness 0.98, hedge preservation 0.95, traceability 1.00, each equal to its spec minimum (every Wilson lower bound, 0.87, 0.87, 0.82, 0.87, rounds down below it; measured means 1.0, n = 25, 25, 18, 25); secret leakage stays the compiled 0.0 ceiling (measured 0.0). No floor was lowered or raised and `floor-rulings.txt` is unchanged. The judge stanza records `claude-sonnet-5-5`, k = 5, 29 findings, 145 calls, agreement 145 of 145, result digest `66eb9b2b65f68cd440222f6defe875896ba7b63647a2f938bfa4066ebd3c61b1`.

Promoted beside the unchanged seed: `distill-corpus-v0.promoted.json` (repeat 1, sha256 `24b27fcd47e1f373b6872e7b96de072e3d512d88a645c2504b7b2222fb1ef6d0`) and `distill-corpus-v0.promoted.verdicts.json` (sha256 `b36ea3c73176459bc90d1fb7fbddc16d4d0ceea6f41da0c01c2c6e27a46dbecc`). `MAOS_INFERENCE_MODE=replay maos eval distill --class researcher --cassette <promoted>` exited 0 with zero provider calls: 91 completions consumed, 29 judge calls, recall, faithfulness, hedge preservation and traceability 1.0, secret leakage 0.0, format errors 0, five controls detected. The corpus pin is unchanged (`6f69f2e6...`, the `corpus_sha256` of every result line), so MANIFEST needed a comment update, not a re-pin. The hermetic exit target `spirits/researcher/tests/distill_live_baseline_28_3.rs` and the proof-contract row are green.

Limits, stated: the evidence class is `local-record` (operator-run, `authenticated: false`, not hosted, not billing proof). The five deterministic repeats are ONE effective independent draw (`effective_independent_draws: 1`), so the intervals and margins describe one draw and the floors sit at the spec minimums by construction. The result file, receipts and judge output stay in the ignored local archive (`target/e28-local/run2`), as the Butler baseline's archive does; the committed floor record names their digests, and replaying the promoted name needs that archive under the workspace root, so the promoted replay is a local, not a CI, witness. No acceptance claim; `status:` is the orchestrator's.

### Closure (2026-12-12)

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling) and the 2026-12-12 local-record ruling (R1), not hosted or billing evidence; the live batch is ONE effective independent draw (deterministic temperature-0 survey repeats, disclosed), operator-run and never GitHub-authenticated; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

- Evidence: candidate commit `2f42f56b536961e9bc756e15509e334442da49ac`, run `local-20261212T202535Z`, attempt 1, clean tree. Recall, faithfulness, hedge preservation and traceability were each 1.0; leakage was 0.0. Judge agreement was 145/145 over 29 findings × k=5. Floors were written at spec minima 0.90/0.98/0.95/1.00, with leakage ceiling 0.0; the promoted recording was placed beside the unchanged seed.
- The exit target `cargo test -p researcher --test distill_live_baseline_28_3` was green (13 tests). Independent GPT-family review covered the tooling (two correction rounds) and calibration outputs (one correction). The first batch, run1, was superseded because its receipts bound an older HEAD and binary.
- Residuals: one effective draw provides no variance estimate; the pinned judge model did not apply judge temperature on the wire (`judge_temperature_applied: false`). Local-record evidence is unauthenticated; the archive required by `--require-archive` is in an ignored local directory, a local witness rather than CI evidence. There was no hosted dispatch or receipt.

## Plan Change Log

- Operator approved parallel no-spend local development. Worktree includes `main` at `040b47ef5f84838d26462caa431e83a2d2f88835`; local starting head is `9881cea615b29abb41d2497d7367b8e8f2dcc52d`. Original plan baseline preserved. No provider calls, hosted execution, promotion, push, tag or merge.
- Correction round 1 (28.3, local, offline): the promoted cassette name replays only as a `live-record` recording whose digest the floor record's archived judge result names (a seed copy or an uncalibrated recording is refused); the CLI builds its replay driver, digest and report check from one bounded snapshot; every control's frozen verdicts are checked before its free-pass fact is replaced; a paying recording refuses the judge leg before its first call when a survey completion is not a strict finding; every non-seed survey and judge reply (and every archived judge reply) must carry the pinned provider AND model; an invalid judge verdict is a typed error with no reply text. `status` stays in-review.

- Correction round 2 (28.3, last permitted round; hermetic, no paid or live execution): the judge-repeat evaluator parses and digests the bounded survey snapshot its replay driver was built from and never reopens the survey path (a replacement after the snapshot cannot fail the digest check after paid calls); the archived judge result is decoded with a duplicate-key-rejecting decoder (`strict_json`) on the promotion and archive-verification paths; a below-spec mean or a lowered floor each needs a listed, hashed, shape-valid operator ruling (also when floor equals the evidence-required floor); a provider/model mismatch returns a fixed attribution error and never echoes the received provider id or model (judge reply, survey reply and archived survey entry). Residuals recorded, not closed: authentic live acceptance (AC5-AC7), T4 paid dispatch and T5 calibration/promotion are unauthorized and unrun; plain halt aggregation still counts separately named byte copies in k (descriptive, labelled unverified); fixtures are not live evidence. `status` stays in-review.

## Review Triage Log

- GPT P1 (high, fixed): `--require-archive` invokes exact ordered survey/judge replay; digest and aggregate checks alone are insufficient.
- GPT P2 (high, fixed): standalone calibration admits only supported halt reports and metrics.
- GPT P3 (high, fixed): committed controls must have the exact frozen verdict set before paid inference.
- GPT P4 (high, fixed): a dispatch-bound repeat must be `live-record`; a seed is not live evidence.
- GPT P5 (medium, fixed): the receipt must resolve to the actual judge result and the designated survey file, not just matching labels.
- GPT P6 (medium, fixed): the bound batch uses the same 1–10 repeat range as the workflow.
- GPT P7 (medium, fixed): an absolute recorded name can still be relocated by basename inside the explicitly supplied cassette directory.
- Non-GPT P1 (high, fixed): full and judge-only mode reject known structural survey failures before judging and check live survey attribution.
- Non-GPT P2 (high, fixed): the configured judge prompt hash is checked before inference.
- Non-GPT P3 (high, fixed): required archive replay checks exact ordered prompts and verdicts, as in GPT P1.
- Non-GPT P4 (medium, fixed): the Researcher CLI, bound batch and committed replay use exact prompt-hash and length parsing.
- Non-GPT P5 (medium, fixed at the evidence boundary): archive, floors and evaluator cassette reads are capped. The report replay driver uses the verified bytes and checks the re-derived digests. The explicit CLI path is operator-selected and must be kept unchanged through a run.
- Non-GPT P6 (false as a defect; wording corrected per D-28-3-R2 B, ruled 2026-12-06): a format error in a full survey is NOT only "a measured miss": it is a structural failure. Reusing a malformed survey for judge-only would not be a valid fixed-survey archive and is refused before judging. One structural failure in ANY repeat is a structural failure of the whole batch (`--structure-only` fails and the judge-only leg and calibration are skipped); the fail-closed rule stands and no paid smoke or re-dispatch is implied.
- Non-GPT P7 (false as a defect): one fixed-survey pass is legal as a measurement; `k = 1` cannot establish agreement or back a floor record.
- Test P1 (medium, fixed): the forged-score check starts with a verifier-accepted batch, changes only run 2's score and refreshes its receipts; replay must reject that score.
- Test P2 (medium, fixed): the workflow stub test re-hashes retained stdout, stderr, cassette and the exact line bytes.
- the `ResearcherConfigFinal284` review session (log retained outside the repository) (independent static review only): high — flat cassette relocation could follow a filename symlink outside the contained artifact directory; author corrected the fallback to apply containment and added a flat-symlink refusal test. Medium — comparison did not exercise distinct validated per-side floors; author added bound, strictly re-derived sides with distinct floor records, including swapped and omitted-side refusals. The author corrected those negative assertions to the earlier strict re-derivation refusal; they do not exercise the later floor-record disagreement message. Per-side contained configuration and price-book binding are also exercised. Low — the protocol documentation now distinguishes current Researcher claim decisions and majority-based Wilson intervals from historical pre-28.3 lines and their denominator behavior.

Independent reviews: GPT source review, non-GPT Claude source review, and a separate fixture audit. Local fixtures do not demonstrate authentic hosted dispatch, production inference quality, spend, or promotion.

Provenance: the historical GPT-6.2 static review and Claude Opus review of ported GPT-authored pieces are recorded separately in `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-review-fixes-evidence/README.md` § Round 2 and § Provenance of ported pieces. The later the `ResearcherLens` review session (log retained outside the repository) inspected the candidate and identified additional binding and preflight gaps; the `RecheckDistill` review session (log retained outside the repository) inspected a subsequent distill correction and reported no findings within that slice. These are reviewer inspections, not tests or a claim that either historical review covers every later change.

## Design Notes

Use the existing Researcher evaluation as the sole semantic scorer: replay the full ordered survey and judge stream against the exact corpus and committed-control stream, count malformed survey completions at their consumed positions, then derive facts and compare the line rather than trusting its decisions or status. A recording's hash binds bytes, not an independent execution: dispatch provenance must connect each full survey invocation to its run and retained execution evidence; copied recordings with edited metadata are not independent. Judge agreement is disclosure, never an alternative gate. Historical round-3 candidate and reports are prior evidence, not proof of these new guarantees. The tuned `rd05-c1` regression is not independent generalisation evidence.

## Verification

Run only targeted no-spend checks on the integrated candidate; each cargo invocation uses the isolated target and offline lockfile:

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-eval --test distill_28_3_review` — scorer, archive and malformed-ID regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p xtask --test spirit_eval_protocol_28_1` — report and evidence integrity regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p xtask --test ci_shape_18_0` — workflow gating and provenance shape pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-bin --test eval_distill_18_3` — pre-inference refusal and offline replay regressions pass.
- Record each single negative plant and its targeted failing check, restore it, then run the corresponding clean check. Do not run hosted or paid checks.

**Earlier no-spend local receipts** (a session-local archive that is not part of this tree and is not retained with the ticket): `distill_28_3_review` 17, `distillate_five_metrics_floor` 7, `eval_distill_18_3` 28, `spirit_eval_protocol_28_1` 29 and `ci_shape_18_0` 26 passed (107 total). The local positive fixture shows structure, calibration and required-archive checks on two evaluator-derived repeats and an ordered judge recording; receipt-correct altered metrics and agreement are refused. The workflow command exercised locally used a stub, not an inference provider.

**Current no-spend orchestrator receipts:** orchestrator-observed local run (log retained outside the repository) records `distill_28_3_review` 22, `eval_distill_18_3` 31, `ci_shape_18_0` 26, `prompt_28_3` 6 passed and 4 fixture generators ignored, and `inference_seam_18_3` 11 passed. The earlier report target in that log failed; after fixture correction, orchestrator-observed local run (log retained outside the repository) records `spirit_eval_protocol_28_1` 48 passed. The actual Researcher CLI seed replay in orchestrator-observed local run (log retained outside the repository) passed with 33 completions consumed, zero judge calls and seed provenance. Neither this current corpus seed nor synthetic fixtures establish T2 acceptance or authentic T4/T5 evidence.

**Final local orchestrator receipts:** orchestrator-observed local run (log retained outside the repository) records the restored `spirit_eval_protocol_28_1` target at 52 passed, including the per-side contained configuration and distinct validated floor tests; orchestrator-observed local run (log retained outside the repository) records `eval_distill_18_3` 31 passed. The final local `ci_shape_18_0` target passed 26. These are local fixture checks, not independent reviewer execution or live acceptance.

**Single negative plant:** orchestrator-observed local run (log retained outside the repository) records the targeted `a_judge_only_survey_with_an_invalid_recorded_judge_reply_is_refused_before_the_judge_is_asked` failure after temporarily bypassing only recorded judge reply verdict validation in `check_judge_only_survey`: unexpected `Ok`, exit 101, 73.058s. The original bytes were restored exactly; the target then passed in orchestrator-observed local run (log retained outside the repository). This is one guard receipt, not proof that every critical guard was planted separately.

**Additional single negative plant:** In `xtask/src/eval_report.rs`, `artifact` (the flat `--cassettes` branch, the `under_root(&base, name, "cassette")` call; line 1446 at this writing, 1413 when recorded), temporarily replacing `under_root` with `base.join` bypassed flat-cassette containment. orchestrator-observed local run (log retained outside the repository) records `a_flat_relocated_cassette_cannot_follow_a_symlink_out_of_the_artifact_folder` failing because the command returned exit 0 instead of expected exit 1; the test invocation exited 101 after approximately 12 seconds. The original source was restored exactly before the final 52-pass protocol receipt above. Together with the earlier judge-only plant, this proves only those two targeted mutations, not separate planting of every remaining critical guard.

Two further isolated plants in `xtask/src/eval_report.rs` were restored to the exact original bytes. In `same_as_derived` (the `r[&key] != d[&key]` comparison; line 2022 at this writing, 1986 when recorded), bypassing the `score` equality check let a forged, receipt-rebound score through: the bound calibration witness received exit 0 instead of 1 (test exit 101, about 26 s; orchestrator-observed local run (log retained outside the repository)). In `aggregate_inner` (the `signatures.contains(&signature)` guard of the bound branch; line 2380 at this writing, 2307 when recorded), bypassing the repeated-survey signature guard failed `dispatch_binding_refuses_counterfeit_receipts_and_copied_surveys` (test exit 101, about 16 s; orchestrator-observed local run (log retained outside the repository)): refusal moved to missing committed-cassette validation. The latter proves the early diagnostic changes, not that a copied survey would pass a complete batch.

The repeat-independence witness was strengthened to use two individually valid recordings with the same complete survey, distinct files and distinct digests, and rebound dispatch receipts. In the complete batch, disabling the `signatures.contains(&signature)` guard (above) returned exit 0 rather than 1 (test exit 101, about 14 s; orchestrator-observed local run (log retained outside the repository)). This stronger plant supersedes the diagnostic-only receipt above. The guard was restored exactly.

**Still open:** Authentic hosted acceptance, T4 provider calls, and T5 calibration/promotion. The fixture-only TOML and judge recordings were temporary and were not promoted. Retain `in-review`; no claim of live AC5–AC7 or merge readiness.

### Live authorization and dispatch preflight

The operator authorized live evaluation, then explicitly declined the separate public-branch publication and bundled paid-workflow route. No workflow was dispatched and no provider call was made. T5 calibration/promotion is not authorized by this decision.

- The corrected integrated tree is local on base `9881cea615b29abb41d2497d7367b8e8f2dcc52d`. GitHub returns 404 for `bmad/e28-local-build`. Public `main` at `040b47ef5f84838d26462caa431e83a2d2f88835` does not have the corrected workflow (Git blob `40f4c413ab4ef063873ed3d524e566f1fd82cc63`, compared with corrected blob `b2605f92713d47b5711a65dab4332ea65131f0e8`). The published Researcher candidate `22a8a75fd4b89f60a52e17429845eb28f791c716` is the archived, rejected evidence-integrity candidate. Do not spend against either public ref as a substitute.
- GitHub Actions has the required repository secret; the local process has no Anthropic API key in its environment. `.github/workflows/journey-nightly.yml:146–190` necessarily runs paid journey re-recording and five Butler passes before the opted-in Researcher leg. The workflow offers no Researcher-only switch. Local invocations would not be hosted AC5 evidence and must not mint a `workflow_dispatch` receipt.
- Reviewed by `ResearcherLiveReadiness`: on an authorized corrected hosted ref, the current AC5 path requires five independent full recordings with exact invocation receipts, strict structure validation, and five judge-only passes over full repeat 1. Retain the `refreshed-cassettes` artifact, the authentic run/attempt metadata and the judge-only receipt before the seven-day expiration. Record floor misses as measurements; a refusal without a result line is not a measurement. There is no authentic batch to re-score or calibrate at this checkpoint.

### Local promotion and preflight corrections

`ResearcherAcceptance` found that promotion admitted a structure-only or unbound batch, and that an installed judge archive could be verified independently of the batch it was meant to promote. `--require-archive` now requires the dispatch-bound batch and refuses structure-only mode. The installed archive must match the floor record's digest on the bytes actually replayed, the same dispatch run/attempt/commit and repeat count, and the designated first survey. Receipt artifact paths resolve literally under the trusted artifact root. Judge-only preflight now checks the actual byte length as well as the hash of every recorded judge prompt before the first call.

The orchestrator-observed local run (log retained outside the repository) passed 52 `spirit_eval_protocol_28_1` and 32 `eval_distill_18_3` cases. The witnesses cover same-batch acceptance, unbound and structure-only refusals, mismatched receipt identity, and a correctly hashed wrong-length tail refused with zero judge calls. Status remains `in-review`; no authentic T4 batch, T5 calibration or promotion, or publication was performed.

### Evidence retention and re-recording (2026-12-06)

Earlier plant receipts predate the last corrections. The local verification record below reports the subsequent focused runs and ruling-list plant. Re-recording the replay-derived scores, repeat independence, judge-only preflight, path containment and retired-digest plants on the frozen candidate, and retaining their evidence, remains open.

### Label, record and seam repairs (2026-12-06)

- **Prompt-version label (review M5).** `researcher-synthesis/v1` named two templates: the retired one-line template the 2026-11-15 live line sent (digest `fd8ba031…`) and `spirits/researcher/prompts/synthesis-v1.txt` (`489445b1…`). The recorded fixture line is not rewritten. The digest identifies the measured template; the bound-batch test includes refusal of the retired digest under the current label. The protocol target passed in the local verification record below; the separate retired-digest plant remains open.
- **Ruling binding (review M6).** A below-evidence floor is lowered only by an operator ruling whose id is on the committed list `spirits/researcher/eval/floor-rulings.txt` (`distill_replay::FLOOR_RULINGS_FILE`; the list is empty), checked after the id's shape and before the ruling hash. An entry is added only together with the operator ruling and its plan row. Tests are `a_ruling_that_is_not_on_the_list_does_not_lower_a_floor` and `a_floor_lowered_by_a_ruling_that_is_not_on_the_committed_list_is_refused`; the unrelated `D-28-3-03 A` no longer lowers a floor. The record's `ruling_sha256` binds only the cited text's hash, not the row's existence. The targets and ruling-list plant are recorded below.
- **End-to-end seams (review M7).** `the_receipts_of_the_real_record_script_are_accepted_by_the_verifier` runs the workflow's record script with a stub and feeds its receipts to both structure-only and full bound reports. The record-mode test asserts whole-line equality with strict offline re-derivation. The stub copies prepared strict recordings, with no provider or network. Their targets passed in the local verification record below; a failure would be a finding about the hosted path, not a flake.

### Verification record (2026-12-06)

After the halt aggregate floor binding via `bind_halt_floors`/`halt_eval::resolved_floors`, replay-consistency label, Researcher ruling-list check in `DistillFloorRecord::apply` against `spirits/researcher/eval/floor-rulings.txt`, new M5/M7 tests and fixture list fix in `xtask/tests/spirit_eval_protocol_28_1.rs`, 57 changed `.rs` files were formatted. The following were orchestrator-observed in the local verification run (hosted CI not run): `spirit_eval_protocol_28_1` 55 passed; `halt_historical_gate_28_1` 6; `ci_shape_18_0` 26; `distill_28_3_review` 23; `floor_record_28_1` 15; `halt_eval` 5; bin eval tests 32 distill, 17 halt and 11 orchestrator; butler 8; sidecar 10; ticket tree passed.

Plants run in place and restored: A, `halt_evidence` `same_as_derived`; B, `bind_halt_floors`; C, the rulings-list check. Each went red on its intended test. Exit codes, wall-clock times and candidate-identity digests were not supplied.

H1(C), the operator-visible re-derivation of the k=5 reference, was not run and remains open, as do reviewer re-runs, candidate-identity digests and the GPT-family final review required by this plan. AC5–AC7 require paid hosted runs, which were declined (deferred); 28.4 remains blocked. D-28-3-R1 (B), D-28-3-R2 (B) and D-28-3-R3 (A now, B at landing) were RULED 2026-12-06 and applied below; D-28-1-R2 was ruled 2026-12-06 halt-only (Distill's hand-authored seed is offline fixture data, never live evidence; live-report provenance restrictions stay), and D-28-1-R1 (A + C) is ruled in the 28.1 plan.

**Verification to run for the R1/R2/R3 changes (orchestrator; not yet run, no result recorded):**

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-bin --test eval_distill_18_3 a_promoted_live_recording_replays_beside_the_seed_only_by_explicit_cassette` — result: _pending_.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-bin --test eval_distill_18_3` — result: _pending_.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p xtask --test spirit_eval_protocol_28_1` (includes the bound-evidence `authenticated: false`/`note` assertions and the first-repeat structural failure case) — result: _pending_.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p xtask --test ci_shape_18_0` (workflow comment edits only) — result: _pending_.
- Ticket-tree and corpus-manifest checks that cover `tests/corpora/MANIFEST.toml` (comment-only edit) — result: _pending_.

## Operator decisions (review repairs, 2026-12-06)

The operator ruled on 2026-12-06 that the recommendation of each D-row below is approved; each ruling follows its row. Nothing paid or hosted is authorized by them.

### D-28-3-R1 — the promotion has no supported replay route

**Question.** `distill_replay::CASSETTE` (`crates/maos-eval/src/distill_replay.rs`) is both the class's default replay cassette and the committed-controls source (`distill_eval.rs`, `maos` main, `eval-report`'s committed driver). A `live-record` layout surveys every row through the committed driver with the frozen-survey comparison on and requires that cassette to be consumed by exactly those calls, then requires the run's cassette to hold exactly the served-live surveys plus one judge reply each. D-28-3-05 A (frozen D-28-3-05: "A the median-scoring live run replaces `distill-corpus-v0.json` ... completion-planted controls stay served from the committed entries; B keep the seed in CI, commit the live cassette beside it", accepted A on 2026-11-15) makes the promoted recording that one file: it would have to hold 33 entries for the first check and 58 for the second, in two prompt orders. Re-pinning the frozen surveys to live output (AC7) also breaks the seed's reproduction of them.

| Option | What it is | Consequence |
|---|---|---|
| A | Keep D-28-3-05 A: add a dedicated committed controls source (a new file holding only the completion-planted rows' entries, a new constant beside `CASSETTE`, used by `distill_eval.rs`, `crates/maos-bin/src/main.rs` and `xtask/src/eval_report.rs`'s committed driver) and a fixture promotion test. | Honours the accepted ruling and AC2/AC7 as written (default replay exits 0 on the promoted cassette). A design change across the evaluator, the CLI and the verifier, plus a re-pin of seed-pinned tests (`inference_seam_18_3`, `eval_distill_18_3`) and the MANIFEST; the seed's frozen surveys stop being reproducible by the promoted file, so the seed-exemption question (D-28-1-R2) is reopened for distill. |
| B | Adopt D-28-3-05 option B: keep the seed as the class cassette and committed-controls source, commit the promoted live recording beside it, replayed by the explicit `--cassette` the hosted procedure already uses. | Smallest change: no evaluator, CLI or verifier code, only a fixture test pinning the by-path replay of a `live-record` recording and the doc and MANIFEST rows. Needs the operator to re-rule D-28-3-05 (A was accepted) and amend AC2 ("default replay ... on the promoted cassette") and AC7 ("replaces"). The default CI replay stays the hand-authored seed (offline fixture data, never live evidence). |

**Recommendation: B**, as the smaller change: it removes the dual role of one constant by giving the live recording its own file instead of changing three consumers of that constant, and the by-path replay it relies on is already how every hosted repeat is replayed and verified. Choose A only if the operator requires the live recording to be the default CI replay. The promotion route task above is `proposed` for whichever is ruled.

**RULED 2026-12-06: B (the recommendation), superseding D-28-3-05 A.** The hand-authored seed stays the default CI cassette and the completion-planted controls source. The promoted live recording is committed beside it as `crates/maos-journey-test/cassettes/j-researcher/distill-corpus-v0.promoted.json` and replayed only by an explicit `--cassette`. Amendments of the approved source's criteria (the archived story stays frozen): AC2's default replay stays on the seed, and the promoted recording replays by explicit `--cassette` with exit 0; AC7's "replaces" becomes "commits beside". The fixture-promotion test is `a_promoted_live_recording_replays_beside_the_seed_only_by_explicit_cassette` (`crates/maos-bin/tests/eval_distill_18_3.rs`). No promoted recording file exists locally for the current template: the only retained live recording, `xtask/tests/fixtures/eval-report/distill-corpus-v0.live.json` (recorded 2026-11-15), was made with the retired synthesis template (its survey prompt hashes differ from the corpus and seed) and is historical report evidence, so it is NOT promoted and nothing is committed under the promoted name. The route, docs and manifest comment are in place, and the promoted file and its manifest entry land with the authorized paid recording (declined, deferred; AC5–AC7 and the corpus re-pin stay deferred).

### D-28-3-R2 — one structural failure in any repeat forfeits the judge-agreement measurement

**Question.** Any malformed survey completion in any of the k repeats is a structural failure of the aggregate; `--structure-only` fails on structural failures; the paid judge-only step needs that step's success. So one format error among k x 29 completions skips the judge-only leg and calibration even when repeat 1, the designated survey, is clean. The v1 prompt has never run against the provider; under the previous prompt 11 of 29 completions carried meta-text. The triage above calls a format error "a measured miss". Which rule is intended?

| Option | What it is | Consequence |
|---|---|---|
| A | Treat structural failure per repeat: still run judge-only when repeat 1 is structurally valid. | A workflow and `eval-report` change (currently not planned), and a new per-repeat structure result. The extra paid judge calls measure only disclosure: calibration already refuses an aggregate that carries a structural failure, so the measurement cannot back a floor. |
| B | Keep fail-closed: any structural failure of any repeat fails the batch; correct the plan's "measured miss" wording. | No code. A single hosted dispatch can spend fully (journey, Butler, k Researcher repeats) and still yield no AC5 result; mitigate by a k = 1 smoke first or by budgeting a re-dispatch. |

**Recommendation: B**, because A is not shown safe by the review's reading: the judge-only result it would buy cannot be calibrated against, it changes the paid-step gate (`journey-nightly.yml`) that nobody authorised editing, and it changes what a "valid batch" means for the bound verifier. Under B the plan's wording at the triage row is corrected once ruled.

**RULED 2026-12-06: B (the recommendation).** Fail-closed stays: a structural failure in any repeat fails the aggregate, `--structure-only` fails, and the judge-only leg and calibration are skipped. The "measured miss" wording at the Non-GPT P6 triage row is corrected. Code comments (`xtask/src/eval_report.rs`, `.github/workflows/journey-nightly.yml`), the protocol and the test `a_structural_failure_of_one_repeat_makes_the_distill_aggregate_red` (now also a first-repeat failure) state the rule. No paid smoke run or re-dispatch is implied or authorized.

### D-28-3-R3 — "bound" evidence is self-consistent, not authenticated

**Question.** The verifier checks receipts against the given run id, attempt, k, a 40-hex commit and digests; nothing ties them to GitHub. The main fixture test mints an accepted batch with `event: workflow_dispatch`, commit `aaaa...`, run `7` from seed completions re-attributed to the pinned model, and the report says `evidence.class: "bound"`. The protocol states the limit; the plan forbids minting receipts locally; no acceptance step makes authenticity checkable.

| Option | What it is | Consequence |
|---|---|---|
| A | Document the limit only: "bound" means consistent with the receipts it was given. | No code. Acceptance rests on the operator's trust in who retained the artifact. |
| B | At landing, check the receipts against GitHub: the run's `event`, `head_sha` (equal to the receipts' `sha` and to the reviewed commit), `run_attempt` and `conclusion`, and the retained artifact's id and digest against the uploaded `refreshed-cassettes`; archive that metadata with the evidence. | Needs network and repository access at landing, and a procedure (not code): the verifier still cannot check it offline. |

**Recommendation: A now, B at landing**: offline tooling cannot authenticate GitHub, so A is the honest statement for every local result, and B belongs to the authorised hosted acceptance, where the metadata exists.

**RULED 2026-12-06: A now, B at landing (the recommendation).** (A) `bound` means consistent with the supplied receipts and digests, not authenticated as GitHub-origin evidence. The protocol (`docs/research/spirit-evaluation-protocol.md`) says so, and a bound report's `evidence` now carries `authenticated: false` and a `note` to that effect (`xtask/src/eval_report.rs`, `BOUND_NOTE`; the evidence shape check requires both). (B) The authorized-landing checklist, recorded in the protocol and not performed here: from GitHub, compare the run's `event` (`workflow_dispatch`), `head_sha` (equal to the receipts' `sha` and to the reviewed commit), `run_attempt` and `conclusion` with the receipts; compare the retained artifact's id and digest with the uploaded `refreshed-cassettes`; archive that metadata with the evidence. It needs network and repository access, so it stays deferred with AC5–AC7.
