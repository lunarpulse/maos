---
title: 'Researcher distillation preserves uncertainty'
type: bugfix
ticket: 3
created: '2026-11-30'
status: draft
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

- `/home/lunarpulse/dev_ws-e283m/crates/maos-bench/src/distill_eval.rs` — `evaluate_with_repeat` builds Researcher facts, consumes committed/live providers, judges, scores and emits lines; `distill_floors` currently runs after calls. Reuse its real evaluation path rather than duplicating scoring logic.
- `/home/lunarpulse/dev_ws-e283m/crates/maos-eval/src/distill_replay.rs` — `score`, `claim_decisions`, `fully_consumed`, `judge_request`, `judge_reply_verdict`, `judge_repeat_counts`, `verify_archive`, `ruling_shape_ok`; the latter slices at a potentially invalid UTF-8 boundary.
- `/home/lunarpulse/dev_ws-e283m/xtask/src/eval_report.rs` — `aggregate`, `distill_body`, `calibrate`, `judge_stanza`, `under_root`: currently compare reported decisions with reported scores, not replayed facts; count is optional outside structure-only, and lexical path checks do not contain ancestor symlinks.
- `/home/lunarpulse/dev_ws-e283m/.github/workflows/journey-nightly.yml` — existing dispatch, full-recording, structure and judge-only sequencing; preserve no-spend behavior while binding future dispatch provenance.
- `/home/lunarpulse/dev_ws-e283m/xtask/tests/spirit_eval_protocol_28_1.rs`, `/home/lunarpulse/dev_ws-e283m/xtask/tests/ci_shape_18_0.rs`, `/home/lunarpulse/dev_ws-e283m/crates/maos-eval/tests/distill_28_3_review.rs`, `/home/lunarpulse/dev_ws-e283m/crates/maos-bin/tests/eval_distill_18_3.rs` — existing report, workflow, scorer and CLI regression seams.
- Supersedes the migrated draft, not its source: archived story `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md` and evidence `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-review-fixes-evidence/README.md`.
- Baseline merge base `86fc60205ff047ea61f27ceff773bbc504a24876`; observed `origin/main` `2398d24849a71d8f32d4c0790fe5c7b7d6011c18`. Rebase or merge the then-current main before review; neither was performed in planning.

## Tasks & Acceptance

**Execution:**
- [ ] `/home/lunarpulse/dev_ws-e283m/crates/maos-bench/src/distill_eval.rs`, `/home/lunarpulse/dev_ws-e283m/xtask/src/eval_report.rs` — extract/reuse a no-network strict re-scoring seam over the digest-bound corpus, committed controls and each full cassette; verify ordered prompt matching and complete consumption, derive decisions, all metrics, format errors, exact controls and structural status, then compare every reported value. Calibration must consume this re-derived report, not `--result`'s unverified distill aggregate.
- [ ] `/home/lunarpulse/dev_ws-e283m/.github/workflows/journey-nightly.yml`, `/home/lunarpulse/dev_ws-e283m/xtask/src/eval_report.rs` — bind full runs to an expected dispatch and repeat count with per-invocation provenance recorded at collection; reject absent/mixed/duplicated provenance, duplicated surveys and judge-only lines. Do not infer independence merely from path, inode or whole-file hash; retain dispatch execution evidence and fail closed when independence cannot be established.
- [ ] `/home/lunarpulse/dev_ws-e283m/crates/maos-eval/src/distill_replay.rs`, `/home/lunarpulse/dev_ws-e283m/xtask/src/eval_report.rs` — bind judge-only class, corpus, fixed survey and k to the designated batch run; replay the survey and ordered judge entries against exact generated prompts and pinned model, derive every boolean verdict and agreement, and compare result fields. Archive verification must require and re-hash both underlying artifacts when archive proof is required; reject non-boolean replies at every position.
- [ ] `/home/lunarpulse/dev_ws-e283m/crates/maos-bench/src/distill_eval.rs`, `/home/lunarpulse/dev_ws-e283m/crates/maos-eval/src/distill_replay.rs` — resolve floors and all known structural preconditions before any paid inference; validate every consumed judge-only survey prompt and strict completion before making any judge call. Reject malformed UTF-8 decision IDs without slicing panics and before inference.
- [ ] `/home/lunarpulse/dev_ws-e283m/xtask/src/eval_report.rs`, `/home/lunarpulse/dev_ws-e283m/crates/maos-eval/src/distill_replay.rs` — resolve workspace-root-relative evidence and judge-result paths consistently, including `--root .`; reject ancestor-symlink escapes before opening. Preserve the explicitly supplied external cassette-directory contract.
- [ ] `/home/lunarpulse/dev_ws-e283m/xtask/tests/spirit_eval_protocol_28_1.rs`, `/home/lunarpulse/dev_ws-e283m/xtask/tests/ci_shape_18_0.rs`, `/home/lunarpulse/dev_ws-e283m/crates/maos-eval/tests/distill_28_3_review.rs`, `/home/lunarpulse/dev_ws-e283m/crates/maos-bin/tests/eval_distill_18_3.rs` — add deterministic fixtures for every matrix row, forged-but-self-consistent scores and controls, altered/reordered replies, duplicated surveys, invalid preflight and path escapes; prove refusal before inference with call counts. Plant each critical guard separately and show its targeted test fails.
- [ ] `/home/lunarpulse/dev_ws-e283m` — after integrating the then-current main locally, obtain independent GPT review of the full diff and independent non-GPT review of GPT-authored pieces identified in the evidence; address findings, record provenance and no-spend results. Do not merge before v1.1.0.

**Acceptance Criteria:**
- Given a bound complete full batch, when re-scored offline, then its report and calibration reflect only replay-derived facts and the exact required controls.
- Given forged, incomplete, mixed or judge-only evidence, when structure or calibration is requested, then it is refused regardless of plausible reported scores.
- Given valid judge-only archives, when agreement is checked, then ordered replies and both artifacts reproduce the reported counts; tampering or missing required evidence is refused.
- Given invalid preconditions, paths or decision IDs, when evaluation starts, then it refuses without panic or inference; valid in-root evidence and the documented external cassette directory remain usable.

## Implementation Notes

## Plan Change Log

## Review Triage Log

## Design Notes

Use the existing Researcher evaluation as the sole semantic scorer: replay the full ordered survey and judge stream against the exact corpus and committed-control stream, count malformed survey completions at their consumed positions, then derive facts and compare the line rather than trusting its decisions or status. A recording's hash binds bytes, not an independent execution: dispatch provenance must connect each full survey invocation to its run and retained execution evidence; copied recordings with edited metadata are not independent. Judge agreement is disclosure, never an alternative gate. Historical round-3 candidate and reports are prior evidence, not proof of these new guarantees. The tuned `rd05-c1` regression is not independent generalisation evidence.

## Verification

Run only targeted no-spend checks on the integrated candidate; each cargo invocation uses the isolated target and offline lockfile:

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e283 cargo test --locked --offline -p maos-eval --test distill_28_3_review` — scorer, archive and malformed-ID regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e283 cargo test --locked --offline -p xtask --test spirit_eval_protocol_28_1` — report and evidence integrity regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e283 cargo test --locked --offline -p xtask --test ci_shape_18_0` — workflow gating and provenance shape pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e283 cargo test --locked --offline -p maos-bin --test eval_distill_18_3` — pre-inference refusal and offline replay regressions pass.
- Record each single negative plant and its targeted failing check, restore it, then run the corresponding clean check. Do not run hosted or paid checks.
