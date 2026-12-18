---
title: 'The judge and evaluation reports record what was applied'
type: feature
ticket: '2'
created: '2026-12-17'
status: done
baseline_revision: 'dc2446d925e61a7ec15a96a876af7e55d49d8e64'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-the-judge-and-evaluation-reports-record-what-was-applied.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: []
deferred:
  - summary: >-
      The ticket entry's `verify` exit `cargo test -p xtask --lib check_judge_config` runs zero tests; the gate's unit tests live in the `xtask` binary target.
    evidence: |-
      `--lib check_judge_config` reports `running 0 tests` (81 filtered out); `cargo test -p xtask --bin xtask check_judge_config` runs 7 (the gate tests are `include!`d under `main.rs`'s `check_judge_config::tests`). The ticket file is read-only to this run.
    location: >-
      _bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/tickets.toml (entry 2, verify)
    severity: low
  - summary: >-
      In a judge-only repeat record (k > 1) the verdict sidecar's `judge_applied.calls` counts every pass, while the result line's top-level `judge_calls` counts the first pass of each finding.
    evidence: |-
      The aggregate is built from one `Applied` per judge call of every pass; the line's `judge_calls` is `replies.len()`. The sidecar is not read back and only the line is validated against `judge_calls`; with k = 1 (the live record the story's criterion names) they are equal.
    location: >-
      crates/maos-bench/src/distill_eval.rs (judge_applied_calls, live_verdicts call)
    severity: low
---

<intent-contract>

## Intent

**Problem:** The judge's "temperature applied" answer is a boolean inferred from a model list, written into the sidecar and every result line, and a replay presents it as if observed; the judge-config gate demands `temperature`, `top_p` and `seed` the Inference Port never applies; a thinking-only judge reply cut off at the cap is refused with the generic verdict text.

**Approach:** Teach `eval-report` the truthful `judge_applied` form beside the historical boolean; let the host wrapper copy the observation into a caller slot so the bench records one observed `Applied` per judge call (aggregated into the sidecar, never inferred); make every result line cassette-derivable (`unrecorded`/`no_judge_calls` or `pre_s6_replay`); cut the judge contract over to `determinism = "prefer-greedy"` in config, gate and decoder; refuse an incomplete empty judge reply with its reason.

## Boundaries & Constraints

**Always:** Zero change under `crates/maos-kernel-core/src` and `xtask/kernel-core-baseline.toml`; the judge wire body unchanged; no refusal text echoes a supplied value; the frozen promoted verdict sidecar and frozen packets byte-identical; each boundary (A: reader; B: producers; C: config, gate, decoder) leaves the tree green.

**Never:** Edit kernel src or re-pin (blocked path with the exact line count instead); change any `Cargo.toml`, `Cargo.lock`, WIT, workflow, price, default model, pin policy or profile file; change `maos-domain`; touch `maos-providers` beyond one doc comment; write the observed `Applied` into a result line or cassette (33.x/32.3 own that); touch the Spirit replay archive (32.4).

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Historical line | `judge_temperature_applied` boolean | accepted; re-derivation drops that key and `judge_applied` only | other key tampering refused |
| Applied line | `judge_applied` object, rules per state | accepted when every rule holds; must equal the re-derived value | fixed message naming key and rule, never the value |
| Both or neither form | line with both or none | refused | fixed message |
| Live judge, driver publishes | fake driver publishes `Recorded` | sidecar `recorded` with the published values; line `unrecorded`/`pre_s6_replay` | none |
| Live judge, nothing published | slot stays empty | sidecar `unrecorded`/`not_captured` | none |
| Replay / seed | no judge calls vs judge calls | line `no_judge_calls` / `pre_s6_replay` | none |
| Gate row with `top_p`/`seed`/`temperature` | otherwise valid row | `unapplied_setting` naming the key | value not echoed |
| Empty cut-off judge reply | `incomplete()` Some, no text | `invalid judge verdict: ` + IncompleteAnswer text | no provider text |

</intent-contract>

## Code Map

- `xtask/src/eval_report.rs` -- `judge_sampling_provenance`, `judge_applied`, `same_as_derived` loosening.
- `crates/maos-bin/src/model_attribution.rs` -- host wrapper copies the observation into a caller slot.
- `crates/maos-bench/src/distill_eval.rs`, `crates/maos-eval/src/distill_replay.rs` -- per-call observation, aggregate, `live_verdicts`, line key, `judge_reply_verdict`, `JudgeRow`.
- `tests/judge-config.toml`, `xtask/src/{check_judge_config,corpus_types}.rs`, `xtask/tests/fixtures/{clean,violation}-judge-config` -- gate and config cutover.

## Tasks & Acceptance

**Execution:**
- [x] Boundary A: reader accepts both forms; tests `eval_report_judge_applied*`.
- [x] Boundary B: host wrapper copy, per-call aggregate, sidecar and line.
- [x] Boundary C: prefer-greedy config, gate, decoder, incomplete-empty refusal.

**Acceptance Criteria:** the eight criteria of the story, each proven by the story's named tests and exits.

## Implementation Notes

- Operator approved the plan checkpoint on 2026-12-17 (as written, all boundaries).
- Harness has no subagent tool: implemented in the main session and review lenses run sequentially by the same worker.

- Plan checkpoint: the operator approved the plan on 2026-12-17 (as written, all boundaries).
- Commits: A `278abf39` (reader), B and the judge decoder `92e3892f` (wrapper copy, per-call aggregate, sidecar `judge_applied`, line `judge_applied`, incomplete-empty refusal), C `42dd4e76` (prefer-greedy config, gate, fixtures), then the clippy alias fix and this plan.
- Design: `same_as_derived` drops `judge_temperature_applied` from the reported side and `judge_applied` from the derived side only when the reported line is historical; every call site (require-archive, archived judge-only result, judge-only replay, non-archive re-score) shares it. The result line is `unrecorded`/`no_judge_calls` or `pre_s6_replay` computed from `judge_calls`; the observed `Applied` is only in the sidecar.
- Slot sharing measured: the bench slot reaches the provider driver through `InferencePortAdapter` and the router (the fake-driver tests in `eval_distill_18_3` observe it), and through the host wrapper by copy (`a_caller_installed_slot_receives_the_observation`). A request whose bench slot stays empty is not recorded by `CassetteRecordProvider`/`CassetteRecordPort` (existing rule: an installed, empty slot means no captured pair); every recording fake driver in `eval_distill_18_3` therefore publishes, and the one that publishes nothing records no judge entries.
- Migrated tests (original claim kept): `eval_distill_18_3` `record_through_the_router_...` (sidecar/line provenance: now the sidecar's observed `judge_applied` and the line's `pre_s6_replay`; every other claim in it untouched), `a_live_recording_replays_beside_the_seed_only_by_explicit_cassette` (default seed replay `no_judge_calls`; explicit recording replay `pre_s6_replay`); the stubs `StubProvider`, `FlippingJudge`, `ScriptedJudge`, `Counting` publish an observation so the recorder keeps recording judge replies; `judge_incomplete_empty_keeps_the_invalid_verdict_refusal` replaced by `judge_empty_incomplete_is_refused_with_reason`; `non_zero_temperature_fails` became `non_prefer_greedy_determinism_fails`; `bad_prompt_hash_format_fails`, `json_round_trip`, `violation_judge_config_fails` and both fixtures moved to the new row shape; the `distill_28_3_review` stale-hash test gained the `determinism` key its inline row now needs.
- Planted reds (each restored with `cp` from a copy and confirmed with `git diff --stat`): (1) `model_attribution.rs` publish into the caller slot removed: both `a_caller_*` tests red at the slot assertion, after the frame assertion passed (frame still journaled); touch-to-red 3 s, restore+green 5 s total. (2) `judge_reply_verdict` incomplete branch made unreachable (`&& false`): `judge_empty_incomplete_is_refused_with_reason` red at the reason assertion (left: generic text, right: cut-off text); 3 s total. (3) Aggregate `all(== first)` replaced by `any(== first)`: row "recorded calls disagree" red (`recorded` instead of `mixed`); 2 s total. The literal "any recorded call is greedy" plant also reddens the all-false row first, so the plant that isolates `mixed_values` was used and the deviation is recorded here. (4) `same_as_derived` returns Ok for a historical line: `historical line with another key tampered` expected exit 1, got 0; 14 s. (5) `same_as_derived` always treats the line as historical: `a judge_applied that is not the re-derived one` expected exit 1, got 0; 11 s. Plants 4 and 5 use `completions_consumed` (not `judge_calls`) as the other key and `reason` for the Applied tamper, each asserted different from the original before the run. (6) and (7): the real config with `top_p = 1.0` added is refused with exactly `unapplied_setting`/`top_p`, and with `determinism = "greedy"` with exactly `determinism`, each copy asserted different from the clean config (`an_otherwise_valid_real_config_is_refused_for_exactly_the_guard_it_breaks`). The planted-red for criterion 5 (restore the model-list inference) was not run as a mutation: the recorded-greedy assertions are exercised with a driver that publishes `greedy_applied: true` for `claude-sonnet-5-5`, a model the list says rejects sampling (`the_sidecar_records_what_the_driver_published_not_what_the_model_list_says`), and `anthropic::temperature_applied` no longer appears in `distill_eval.rs`.

## Review Triage Log

### 2026-12-17 — Review pass
- verdicts: 3 findings — high 0, medium 0, low 3, false 0, maybe-false 0
- findings:
  - `[low]` `[defer]` The entry's `verify` exit `cargo test -p xtask --lib check_judge_config` runs zero tests (the gate's unit tests are in the bin target) — recorded under `deferred`; the real target `--bin xtask check_judge_config` ran 7 and passed.
  - `[low]` `[defer]` Judge-only repeat sidecar counts every pass in `calls` while the line's `judge_calls` counts first passes — recorded under `deferred`.
  - `[low]` `[reject]` `judge_applied` is `pub` in `maos-bench` though only the sidecar path uses it — the spec names it as the one aggregate function the sidecar uses and the truth-table test lives beside it; narrowing visibility would not remove any defect.
- Review ran sequentially in the main session (no subagent tool): one quick lens over the diff, the grep of every reader of `judge_temperature_applied`, `judge_applied` and `[judge.*]` (`rg` over `crates xtask tests`), and a check that no added source comment carries a ticket ref, criterion number or ruling id.

## Verification

**Commands:** see `## Auto Run Result`.

## Auto Run Result

Status: built

- Summary: the evaluation report accepts the historical boolean and the `judge_applied` object (and only those); the host wrapper copies the observation into a caller-installed slot; the judge records one `Applied` per call and writes the aggregate into the verdict sidecar (never an inferred boolean); every result line says `unrecorded` with `no_judge_calls` or `pre_s6_replay`; the judge contract is `determinism = "prefer-greedy"` in config, gate and decoder; an empty cut-off judge reply is refused with its reason.
- Files changed: `xtask/src/eval_report.rs` (validator, re-derivation loosening), `crates/maos-bin/src/model_attribution.rs` (publish copy), `crates/maos-bench/src/distill_eval.rs` (per-call slot, aggregate, line key, tests), `crates/maos-eval/src/distill_replay.rs` (`live_verdicts`, `judge_reply_verdict`, `JudgeRow`, tests), `crates/maos-providers/src/request_plan.rs` (doc comment), `tests/judge-config.toml`, `xtask/src/{check_judge_config,corpus_types}.rs`, both judge-config fixtures, and the tests in `xtask/tests/{spirit_eval_protocol_28_1,check_judge_config_integration}.rs`, `xtask/src/tests/check_judge_config_tests.rs`, `crates/maos-bin/tests/{eval_distill_18_3,reasoning_intent_applied_32_1}.rs`, `crates/maos-eval/tests/distill_28_3_review.rs`.
- Review findings: patches applied 0; deferred 2 (see `deferred`); rejected 1 with its reason in the triage log.
- Follow-up review recommendation: `false` (no patched entries).
- Verification (all exit 0, `--locked --offline`, `env -u CI -u GITHUB_ACTIONS`): `check-kernel-baseline` PASSED (29349 lines pinned 29349); `check-judge-config` PASSED (1 entry); `maos-eval --lib judge_empty_incomplete_is_refused_with_reason` 1 passed; `maos-bench --lib judge_unrecorded_applied_is_null` 1; `judge_applied_truth_table` 1; `maos-bin --test reasoning_intent_applied_32_1 a_caller_installed_slot_receives_the_observation` 1 (the file: 12 passed); `xtask --test spirit_eval_protocol_28_1 eval_report_judge_applied` 3; `xtask --test check_judge_config_integration` 6; `xtask --lib check_judge_config` 0 tests (see deferred; `--bin xtask check_judge_config` 7); `maos-bin --test eval_distill_18_3` 45; `eval_spirit_replay_28_4` 15; `residual_closure_29 frozen_packet_hygiene_29_2` 5. Also `a_local_record_batch_is_bound_calibrated_and_never_taken_for_hosted` passed with the new historical and tamper assertions. Whole suites of `maos-eval`, `maos-bench`, `xtask`, `maos-providers` green; `maos-bin` red only in four targets that are red identically at baseline `dc2446d9` (`crypto_real_boot_20_13` 1 failed, `directed_task_22_4` 1, `spawned_scope_17_3c` 7, `wasm_skill_authoring_20_8` 1). `cargo fmt --all --check` clean. Clippy (`--all-targets -- --cap-lints warn`) on `maos-eval maos-bench maos-bin xtask maos-providers`: no diagnostic on an added line after one type-alias fix.
- Kernel proof: `git diff --stat dc2446d9 -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` empty; no `Cargo.*`, workflow, WIT or `maos-domain` change; the promoted verdict sidecar and frozen packets untouched.
- Residual risks: the `verify` zero-count exit and the repeat-mode `calls` count above; a driver that publishes nothing for a judge request records no cassette entry for it (existing recorder rule), which the real drivers never do.

## Review fix round

Planted reds were each restored with `cp` from a copy; commands ran with `env -u CI -u GITHUB_ACTIONS cargo ... --locked --offline`.

1. **Provenance form validated before comparison** (`xtask/src/eval_report.rs`). `same_as_derived` now validates the reported line's sampling record (exactly one of the historical boolean or a valid `judge_applied` object) on every path that reaches it (ordinary batches, archived judge-only result, judge-only calibration), then drops only the reported boolean and the derived object, and only for a valid historical-to-current comparison; two historical sides compare their booleans. Test: `a_bound_batch_and_its_fixed_survey_reproduce_the_calibration` runs both keys, neither key, a string boolean, a numeric boolean and a tampered object through the calibration and the `--require-archive` path; each fails with the specific provenance text. Planted red: validation removed and the loosening made unconditional, the test fails at `calibrate both keys`.
2. **Empty slot no longer suppresses recording** (`crates/maos-bin/src/cassette_replay.rs`, `attributed_to_pin`). A published observation still decides; a slot left empty records when the reply's own attribution names the request's pinned model, and is refused otherwise. Tests: `a_driver_that_publishes_nothing_leaves_the_sidecar_unrecorded_not_false` now replays the written cassette through `maos eval distill` to the same `judge_calls`; `an_unobserved_reply_from_another_model_is_refused_and_not_recorded`. Planted red: skip-on-empty restored, the replay fails with `CASSETTE EXHAUSTED (29 entries consumed)`.
3. **`mixed_values` needs two calls**: `2 <= calls && recorded == calls`; test `eval_report_judge_applied_mixed_values_needs_two_calls` (0 and 1 refused, 2 accepted).
4. **Offline reader for the retired judge contract** (`JudgeConfig::parse_historical`, used by `evaluate_at`/`replay_judge_only_at` with `Completions::Replay` and by the xtask judge-model read; live admission and `Completions::Record` use `parse_live`). The retired contract is exact: no `determinism`, `temperature = 0.0`, `top_p = 1.0`, an integer `seed`. Tests: the historical-line regression in `a_local_record_batch_is_bound_calibrated_and_never_taken_for_hosted` now verifies under a historical config copy; lib tests `only_the_offline_reader_accepts_the_exact_retired_contract`. Planted red: offline reader disabled, the xtask regression fails.
5. **Sampling keys beside `prefer-greedy` refused by presence** in live admission (fixed text, no value; `Setting`/`IgnoredAny` decoding, no `deny_unknown_fields`). Tests: lib `live_admission_refuses_a_sampling_key_beside_prefer_greedy_by_presence`; `a_sampling_key_beside_prefer_greedy_is_refused_before_any_call` (counting stub, zero calls, nothing recorded). Planted red: the presence refusal disabled, both fail.
6. **Gate decoding and wording** (`xtask/src/corpus_types.rs`, `check_judge_config.rs`, `distill_replay.rs`). Forbidden keys and `determinism` decode as `Option<toml::Value>` (presence only; a missing or wrong-typed `determinism` is a violation); the `determinism` and `unapplied_setting` violations name the entry by position, not table name; the ticket and story references are gone from the diagnostics and the `(R3)` from the doc comment. Tests: `a_wrong_typed_sampling_value_is_still_an_unapplied_setting_never_echoed`, `a_wrong_typed_or_missing_determinism_is_a_violation_never_echoed`, `the_sampling_violations_never_render_the_table_name` (text and JSON). Planted red: `seed` back to `Option<u64>` and the table name restored, two tests fail.
7. **Exit and denominators.** Entry 2's `verify` now runs `cargo test --locked --offline -p xtask --bin xtask check_judge_config` (10 tests); every other exit ran at least one test (1, 1, 1, 1, 4, 6, 48, 15, 5). `a_repeat_record_counts_every_pass_in_the_sidecar_and_first_passes_in_the_line` pins the two denominators (it pins existing behavior, so it has no planted red); the behavior is documented where `judge_calls` is computed in `distill_eval.rs`.

## Retrospective fix

The retrospective (F1) found two denominators: the result line's `judge_calls` and `judge_applied` counted the first pass of each finding, while the verdict sidecar's `judge_applied.calls` counted every call of every pass in repeat mode, so the stated `calls == judge_calls` equality failed for `--judge-repeat k > 1`. The review round had documented that as intended; that ruling is withdrawn.

**Decision: one denominator, the first pass of each finding.** The cassette and the scoring are built from the first-pass replies, `judge_calls` counts them, and a replay re-derives the line aggregate from the recording's judge entries taken one per finding; so the sidecar's aggregate now covers exactly those calls (`step_by(repeats)` over the per-call `Applied` list) and equals the line's. The other direction (the line's `judge_calls` counting every call) was rejected: the scoring, the single-pass cassette and every committed line are first-pass objects, and a replay re-derives the aggregate one entry per finding, so counting every call would change what `judge_calls` means for them. Repeat passes' `Applied` values are not carried anywhere: no existing validated place takes them additively, and a new key on a validated line is out of scope. Later passes remain `judge_repeat` statistics (`judge_repeat.judge_calls` still counts every call). Single-pass runs are unchanged; no committed cassette, sidecar, archive or golden changes. The "two denominators, both by design" comment is replaced by the single invariant, and criterion 4 and 8 of the story say so.

**Tests.** `a_repeat_run_has_one_judge_denominator_in_the_line_the_sidecar_and_the_replay` (`eval_distill_18_3`) replaces `a_repeat_record_counts_every_pass_in_the_sidecar_and_first_passes_in_the_line`, which pinned the discrepancy (migrated, not kept: it asserted the behavior this fix removes). For k = 2 and k = 3 over a counting stub it checks: calls made = k times the first-pass count and equals `judge_repeat.judge_calls`; sidecar and line `judge_applied.calls` and `recorded_calls` equal `judge_calls`; line and sidecar aggregates are equal; the offline judge-only replay of that recording gives the same `judge_calls` and `judge_applied`.

**Planted red.** Sidecar aggregate fed the all-passes list again (the old behavior), original restored with `cp` from a copy: the test fails (`left: Number(58)`, `right: 29` on the sidecar `calls`); restored, it passes.

**Registry.** Entry 2's `verify` gained `-p maos-bin --test eval_distill_18_3 a_repeat_run_has_one_judge_denominator` (1 test). Entry 3's `verify` gained the strict legacy replay witness `-p maos-bin --test researcher_8_14c researcher_32_3_strict_legacy_replay` (1 test; retrospective F2). All exits of both entries ran with exit 0 and nonzero counts: entry 2: kernel baseline, judge-config gate, then 1, 1, 1, 1, 4, 6, 10, 1, 54, 15, 5; entry 3: kernel baseline, then 16, 1, 54, 1, 7, 1, 1, 9, 2, 1.

**Checks (exit 0 unless noted).** `-p maos-bench`, `-p maos-eval`, whole `-p xtask` (441 bin tests and every integration target), `-p maos-bin --test eval_distill_18_3 --test researcher_8_14c` (54 and 8), `maos-journey-test` after building `maos-bin` and `maos-cli` (all targets pass except `journey_fleet`, which panics on the environment: `MAOS_T3_RUNTIME must select the provisioned runtime`), `check-kernel-baseline` (29349 lines, pinned 29349); `git diff --stat` over cassettes, spirits and committed goldens is empty.

## Operator ratification (2026-12-18)

The operator (Myoungki Jung) accepts the deviation from acceptance criterion 5 as the ticket now stands: a live record reports the observed judge `Applied` aggregate, and a replay of a v2 recording reports the values recorded in it, where the criterion's original wording had every result line say `unrecorded`. Version 1 recordings and historical evidence still report `unrecorded`. This is an operator decision on the criterion text, not a defect; the criterion's intent (replay is never presented as observed unless the recording observed it) holds.
