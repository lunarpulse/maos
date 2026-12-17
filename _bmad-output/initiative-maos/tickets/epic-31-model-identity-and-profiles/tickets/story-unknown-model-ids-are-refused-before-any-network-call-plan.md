---
title: 'Unknown model ids are refused before any network call'
type: feature
ticket: '5'
created: '2026-12-17'
status: built
baseline_revision: 'b2b91c645d122575ff4249ccc62a69a56f0d90c5'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/tickets/story-unknown-model-ids-are-refused-before-any-network-call.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: [oversized]
deferred: []
---

<intent-contract>

## Intent

**Problem:** Only the composition root's allow-list and Gemini's equality rule keep an unreviewed model id off the wire; a driver used directly, a configured default, and the evaluation and judge paths are not covered, and nothing reports an unexpected change to what the reviewed profile resolves.

**Approach:** One compact projection of the reviewed profile (`known_models`, beside `request_plan`) is asked by the single shared boundary `validate_request_model`, reusing the typed `ModelPinRefused` / `Unconfigured` pair; the judge gets a preflight on the same check; an xtask resolved-facts diff compares a checked-in probe set with a golden and a declared expected-changes file.

## Boundaries & Constraints

**Always:** Refusal happens before any transport call, in the shared boundary, not per driver. Every id in `model-currency.toml` `allowed`, every profile default and the orchestrator holdout pin stay known. Admitted Anthropic request bytes (31.4 goldens) stay identical. The refusal text names provider, id and `xtask/model-profiles.toml` only, and omits an id that is not audit-safe.

**Never:** No kernel edit, no new `ProviderError`/`InferenceError` variant or field, no `Cargo.toml`, dependency, feature, CI or gate wiring change, no image-cap change, no TOML parser in `maos-providers`, no full-resolver link in the runtime, no change to the admission allow-list, defaults, pins, prices, request bodies of known ids, cassette or sidecar schema, no live call. Steward procedure and golden regeneration command belong to 31.6.

</intent-contract>

## Code Map

- `crates/maos-providers/src/known_models.rs` -- NEW compact check, `UnknownModel` (one `Display`, shared with `ProfileError::UnknownModel`).
- `crates/maos-providers/src/provider.rs` -- `validate_request_model(provider, ..)` asks the check; all twelve driver sites pass their provider id.
- `crates/maos-providers/src/request_plan.rs` -- Anthropic parse reused (`anthropic(id).is_some()`); `number` shared.
- `crates/maos-bench/src/distill_eval.rs` -- judge preflight before `distill_floors`.
- `xtask/model-profiles.toml`, `crates/maos-providers/src/model_profiles.rs`, `crates/maos-bin/src/model_profiles.rs` -- full resolver and data (read-only).
- `xtask/src/check_model_currency.rs`, `xtask/tests/model_currency_gate.rs` -- shape and copy-tree plant pattern for the diff tool.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-providers/src/{known_models,provider,lib,model_profiles,request_plan}.rs`, four drivers -- compact check at the shared boundary
- [x] `crates/maos-providers/tests/{known_models_s5,model_profiles_s3c}.rs` -- zero-transport witness per family and entry point; inheritance and boundary cases
- [x] migrated tests (listed in Implementation Notes) -- known ids where the model is incidental, refusal where it is the subject
- [x] `crates/maos-bench/src/distill_eval.rs`, `crates/maos-bin/tests/eval_distill_18_3.rs` -- judge preflight and the rewritten unresolvable-judge test
- [x] `crates/maos-bin/tests/known_models_parity_31_5.rs` -- compact check vs full resolver over the real profile; allow-list, defaults, holdout known; admission stays allow-list
- [x] `xtask/src/model_profile_diff.rs`, `xtask/model-profile-{probes,expected-changes}.toml`, `xtask/model-profile-resolved.golden.json`, `xtask/tests/model_profile_diff_s3c.rs` -- resolved-facts diff and planted reds
- [x] `_bmad-output/.../tickets.toml` -- `verify` for 31.5

## Implementation Notes

- Route full by estimate. This harness exposes no subagent tool, so the build ran in the main session and the quick review lens ran sequentially myself; recorded because the workflow asks for subagents.
- Refusal split (criteria 1, 6): the driver keeps the fieldless `ModelPinRefused` (pin) / `Unconfigured` (configured default). The text with provider, id and `xtask/model-profiles.toml` lives in `known_models::UnknownModel`'s `Display`, shared with `ProfileError::UnknownModel`, and in the judge preflight error; an id failing `audit_safe_model_id` is omitted. No kernel, variant or field change.
- Image budget (criterion 5): local release `maos` (`cargo build --release -p maos-bin --bin maos`, 3m05s) is 61,063,504 B unstripped against 61,059,928 B recorded at 31.4's base; `nm` shows 3,716 B of `known_models`/`validate_request_model`/`request_plan` symbols and no `ModelProfiles` entry point (only `check_default_syntax` and one serde visitor). Headroom was 151,648 B. Not a hosted image measurement.
- Entry points: `rg 'fn complete_recorded|fn check_recording' crates` outside tests finds the four drivers, `admitted.rs` (delegates; covered by `known_models_s5` wrapper test), `provider.rs` (trait default), and replay drivers (`collection.rs`, `collector.rs`, `distill_replay.rs`) that perform no transport call. The collector reaches a driver through `check_recording`/`complete_recorded`, covered per family in `known_models_s5`.
- `maos-bin` re-exports `ProfileSource`/`ResolvedProfile` from `model_profiles.rs` so `xtask` can name resolver results without a new dependency.
- Probe set also includes every id in `model-currency.toml` `allowed`; the audit additionally fails when the profile declares an id the probes omit. Golden generated once from the profile as it stands; expected-changes starts empty.
- Migrated tests and why (model string incidental unless noted):
  - `maos-providers/src/anthropic.rs` unit tests: `claude-3-haiku-20240307`/`test-model` to `claude-haiku-4-5-20251001`.
  - `admitted_models_s1.rs`: Ollama pin test now pins the one known model over an unknown default; the retired-model refusal case uses a known id outside the admitted set (still `ModelPinRefused`, zero calls).
  - `anthropic_5_5_live_leg_correction.rs`: `older_models_keep_their_requested_temperature` keeps only declared older ids; the ids with no family, below baseline or mythos moved to `ids_the_profile_cannot_resolve_are_refused_before_the_wire` (refusal, no transport). Forward-inheritance and golden tests unchanged.
  - `model_resolver_s3b.rs`: unresolved ids still have no plan and now assert the driver refusal instead of a kept temperature.
  - `model_attribution_f1.rs`, `provider_refusals_f2_f4.rs`, `provider_review_20_4.rs`, `recorded_completion_28_4.rs`, `gemini_round_trip_test.rs`: fake ids (`pin-model`, `default-model`, `test-model`, `model`, `admitted`, `ok`) replaced by known ids per provider; pin-refusal assertions keep their meaning (the admitted-gate cases use known ids outside the admitted set).
  - `crates/maos-kernel-core/tests/inference_error_mapping_f2.rs`: `claude-test` to `claude-haiku-5-5`.
  - `crates/maos-bin/tests/model_attribution_cost_f1.rs`: Gemini `gemini-2.5-flash` to `gemini-3.5-flash-lite`.
  - `crates/maos-bin/tests/eval_distill_18_3.rs`: `an_unresolvable_anthropic_judge_keeps_temperature_applied_true` rewritten to `an_unresolvable_anthropic_judge_is_refused_before_any_call` (check text, no sidecar, no recording). The pinned judge still records `judge_temperature_applied == false`.
  - `crates/maos-bin/tests/request_plan_parity_31_4.rs`: `UnknownModel` pattern follows the shared type.
  - Checked and unchanged: `manifest_model_pin_s1`, `ollama_receipt_29_1`, `anthropic_error_body_live_leg`, `io_redaction_and_status_20_4`, `kimi_round_trip_test`, `openai_round_trip_test`, `ollama_round_trip_test` (already known ids).
- Mythos ids (`claude-mythos-5`, `-5-1`, `-5-2`, `-5-3`, `-preview`) are refused by every driver family (`known_models_s5`, parity probe); no profile entry invented.
- Targets that fail the same way on the baseline tree (environment, verified by running them with this change stashed): `crypto_real_boot_20_13`, `directed_task_22_4`, `egress_usage_26_3`, `residual_closure_29` (4 egress_metering tests; its `ollama_receipt` filter passes), `wasm_skill_authoring_20_8::signed`. `operator_plane_24` (stale `maosctl`), `spawned_scope_17_3c` (missing `MAOS_17_2_CGROUP_MODE`) and `bridge_t2_route_17_6` fail on host prerequisites the change does not touch; not rerun on baseline.

## Plan Change Log

## Review Triage Log

### 2026-12-17 — Review pass
- verdicts: 3 findings — high 0, medium 0, low 3, false 0, maybe-false 0
- findings:
  - `[low]` `[reject]` `known_models.rs` mirrors the profile's non-Anthropic grammars and exact ids by hand — guarded by `known_models_parity_31_5` over every declared id, boundary, sample and malformed id; a divergence is red; no cheaper structure fits the image rule.
  - `[low]` `[reject]` `temperature_applied` still answers `true` for an unresolved id — the driver refuses such an id before building a request and the judge preflight refuses it first; the doc now says so; changing the return type would touch every caller for no reachable state.
  - `[low]` `[reject]` `maos-bin` `model_profiles.rs` gains a re-export — needed so `xtask` names resolver results without a `Cargo.toml` change; no behavior.

- Decision (2026-12-17, delegated): test-fixture-only exception for AC12: two model-id substitutions in crates/maos-kernel-core/tests/inference_error_mapping_f2.rs; kernel src, baseline and hash untouched

## Proof (planted reds)

- Refusal (1 plant, `crates/maos-providers/src/provider.rs`, copy kept in `/tmp`): removed `&& crate::known_models::check(provider, model).is_ok()` from `validate_request_model`. Red in about 6 s including the rebuild: `known_models_s5` 3 failed, 3 passed, e.g. `Anthropic Complete pin "claude-3-haiku-20240307": Ok(())` and `Anthropic Complete default "claude-3-haiku-20240307": Ok(())`; mythos test also red. Restore: `cp` of the saved file, `git diff --stat` confirmed only the intended change; green in about 1 s (6 passed, later 7 with the wrapper witness).
- Diff (4 plants, each in a copy of the real tree inside `model_profile_diff_s3c`): changed Opus 5.5 default effort fails naming `anthropic/claude-opus-5-5`; the same change declared in a copied expected-changes file passes; a declared change that did not occur fails; a new Opus 4.8 step fails naming `anthropic/claude-opus-4-8`; plus an undeclared profile id absent from the probes fails naming it. Green control: real tree and its copy, 0 findings, 6 passed.

## Auto Run Result

Status: built

- Summary: every driver refuses, before any transport call, an id the reviewed profile cannot resolve (shared boundary `validate_request_model`, compact `known_models` projection, typed `ModelPinRefused`/`Unconfigured`, no kernel growth); the distill judge is preflighted; an xtask resolved-facts diff with probes, golden and expected-changes file is in place.
- Files changed: see commits `dfb9e3f5` (check, drivers, judge preflight, migrated tests), `2270274c` (`known_models_s5`, `model_profiles_s3c`, `known_models_parity_31_5`), `9e095ee5` (xtask diff module, probes, golden, expected changes, target, `maos-bin` re-export) and the plan commit.
- Review: quick lens run sequentially (no subagent tool). 3 findings, all low and rejected with reasons above; 0 patched, 0 deferred. followup_review_recommended: false.
- Verification (all with `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline`): `admitted_models_s1` 6, `model_profiles_s3c` 4, `known_models_s5` 7, `known_models_parity_31_5` 4, `eval_distill_18_3` 43, `anthropic_5_5_live_leg_correction` 24 (31.4 goldens unchanged), `model_currency_gate` 21, `model_profile_diff_s3c` 6 passed. Whole `-p maos-providers`: 168 passed, 0 failed. Migrated: `model_attribution_cost_f1` 3, `request_plan_parity_31_4` 2, `manifest_model_pin_s1` 13, `residual_closure_29 ollama_receipt` 7, kernel-core `inference_error_mapping_f2` 5, `anthropic_error_body_live_leg` 6, `io_redaction_and_status_20_4` 8, `maos-bench` 141 passed. `cargo fmt --all --check` clean. `cargo clippy` on maos-providers, maos-bench, xtask, maos-bin (libs/bins) and the new/migrated test targets: no warning on added lines; remaining warnings and one `main.rs:6237` error are in untouched code. Not run: `cargo run -p xtask -- prepush`, hosted CI and hosted image measurement (no push in this run).
- Residual risks: hosted image size is a local `nm` estimate only; Ollama models beyond `llama3.1:8b` now need a reviewed `[[models]]` entry when a driver is used directly.

## Review fix round

1. Credential echo (high): `UnknownModel` prints the provider only when it is a recognized provider id (else `<unrecognized>`) and the id only when audit-safe and not credential-shaped (key prefix at a segment start, 32+ alphanumeric run, over 64 bytes); `Debug` is manual and prints only what `Display` shows. Unit tests use key-shaped provider and model tokens and check `Display` and `Debug`.
2. Diff target (high): `model_profile_diff_s3c` requires golden byte equality only when the expected-changes file (read via `expected`) is empty; nonempty-probe, refusal-count and deterministic-rendering checks always run.
3. Major-boundary predecessors (medium): probes `gpt-5.99-astra` and `claude-fable-4-99` added, golden entries added by hand (refused, same text shape); `audit` now reports any family whose immediate baseline predecessor is not probed, with a test that removes each of the two probes.
4. Migrated refusal tests (medium): admitted-gate test pins a known, unadmitted Anthropic id; Gemini pin tests use a different known Gemini model; the credential-echo test sets the credential equal to the driver's known model; the dated-extension control is `{requested}-20250101` per driver.
5. Distill refusal test (medium): judge and survey drivers are counting tripwires, zero invocations asserted in record and replay mode.
6. Kernel-boundary and fixture (medium): the delegated test-fixture exception is recorded above and in the story Notes; the retired Anthropic id in `spawned_scope_17_3c` is migrated to `claude-haiku-5-5` (env logic untouched). `inference_error_mapping_f2.rs` already carries the migrated id.
