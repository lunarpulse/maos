---
title: 'Kimi reasoning is requested on Chat'
type: feature
ticket: 'story-kimi-reasoning-is-requested-on-chat'
created: '2026-12-17'
status: built
baseline_revision: 'c9ee0f630f410f87dc981f6d96943ba68925f0c9'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: [oversized]
deferred:
  - summary: >-
      A Kimi reply cut off by the output cap may carry an explicit `null` `content`, which the shared Chat parser turns into a `Serde` error before it reads usage, so settlement lacks the actual usage.
    evidence: |-
      `parse_openai_response` (`crates/maos-providers/src/openai.rs`) requires a string `choices[0].message.content` before it reads `finish_reason` or `usage`. An empty string `""` is accepted (`length` maps to `MaxTokens` and usage is read); only an explicit `null` fails before usage is read. Settlement then lacks actual usage, which is not necessarily a charge (see `settle` and its reservation fallback in `crates/maos-bin/src/budget_control.rs`). Smallest safe fix, deferred and staying deferred: accept an explicit `null` only for Kimi with `finish_reason: length` as empty visible text, keeping the usage and receipt validation, and never substitute `reasoning_content`. Unlike Anthropic (a thinking-only `max_tokens` reply returns empty text with usage), no checked-in fixture, profile row or design row says what Kimi (or OpenAI) returns for `finish_reason: length` with only reasoning produced; the design row says only that `reasoning_content` is separate from `content`. Settling it needs reviewed vendor evidence of that reply shape; the story rules the parse out of scope and the fix touches the parser every Chat provider shares.
    location: >-
      crates/maos-providers/src/openai.rs parse_openai_response
    severity: medium (unverified)
---

<intent-contract>

## Intent

**Problem:** A Kimi pin goes out on Chat through the shared OpenAI body builder: `max_tokens` plus the caller's `temperature`, and a requested effort is recorded as `EffortNotCarried`. The reviewed facts say Kimi K3.1 Pro always thinks, takes `reasoning_effort` in `low`/`high`/`max`, caps output with `max_completion_tokens`, and has fixed sampling that must be omitted.

**Approach:** Capture byte goldens of the current Kimi and OpenAI Chat bodies first. Then add a reviewed Kimi projection beside the Anthropic one, resolve effort and sampling for Kimi through it, and build the Kimi body from that resolution. Only the provider id `kimi` takes the new path.

## Boundaries & Constraints

**Always:** Vendor facts come only from `xtask/model-profiles.toml` (`kimi-pro`) and the design row (`reasoning-model-adapter-design-2026-11-13.md:67`); the page is silent on what a supplied fixed value does, so the driver omits it and records. Unsupported efforts are never mapped to a neighbor. `Refuse` refuses before any transport call and spends nothing; `check_intent` uses the same resolution. Non-Kimi bytes are identical to the captured goldens. Zero kernel.

**Never:** Edit `crates/maos-kernel-core/src`, its baseline, WIT, any `Cargo.toml`/CI/dependency/feature; add or change any `ProviderError`/`StopReason`/`Degradation`/`Effort` variant or any request/response/usage/options field; touch prices, default models, pin policy, the profile schema, frozen packets, archives or cassettes; build the Responses dialect (33.1) or the Anthropic flip (33.3); regenerate goldens after the cutover; any live call.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Default intent | Kimi pin, no effort, any temperature | `max_completion_tokens`, no `max_tokens`/`temperature`; no `reasoning_effort`; thinking `On`, `SamplingNotSent` when a temperature was set | none |
| Supported effort | `Low`/`High`/`Max` | `reasoning_effort` equals the level; `Applied.effort` set | none |
| Not in the reviewed set | `Minimal`/`Medium`/`XHigh` | no `reasoning_effort`; `EffortNotCarried`; `effort = None` | `Refuse` refuses, zero calls |
| Off | `Off` | `ThinkingOffUnavailable`; thinking `On`; no switch | `Refuse` refuses, zero calls |
| Other providers | OpenAI/Ollama/Anthropic/Gemini | bodies byte-identical to goldens | none |
| Unresolved Kimi id | `kimi-k3-pro` | refused before any call with the existing pin/config refusal | no id echoed |

</intent-contract>

## Code Map

- `crates/maos-providers/src/openai.rs` -- `build_openai_request_body` (`:249`), `exchange` (`:153`), `check_intent` (`:209`), `check_recording` (`:222`) all use `plain_applied`; the Kimi branch keys on `self.provider_id == "kimi"`.
- `crates/maos-providers/src/request_plan.rs` -- add `kimi(model_id) -> Option<KimiPlan>` via the `known_models` Kimi grammar; wire-name constants.
- `crates/maos-providers/src/provider.rs` -- `refuse_unsatisfiable`, `plain_applied`, `validate_request_model` (extract the refusal tail for reuse).
- `crates/maos-providers/src/anthropic.rs` -- the resolve/Facts/Resolution pattern to mirror.
- `crates/maos-providers/tests/kimi_round_trip_test.rs`, `support/wire204.rs`, `recorded_completion_28_4.rs`, `fixtures/kimi_*_response.json` -- existing Kimi tests/fixtures.
- `crates/maos-bin/tests/request_plan_parity_31_4.rs` -- add the Kimi parity test.
- `xtask/model-profiles.toml` `[families.kimi-pro]` -- reviewed facts, read-only.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-providers/tests/fixtures/kimi_chat_bodies/*`, `kimi_round_trip_test.rs` -- capture eight goldens (Kimi + `gpt-4o-mini`, cases a-d) on the unchanged tree, add `kimi_prior_bodies_are_pinned` and `kimi_other_providers_keep_chat_bodies`; commit first -- the reviewed "before"
- [x] `request_plan.rs`, `request_plan_parity_31_4.rs` -- Kimi projection and `kimi_plan_matches_the_reviewed_profile`; no wire change -- one source, parity-checked
- [x] `openai.rs`, `provider.rs` -- Kimi resolution (effort, thinking, sampling, refusal) shared by exchange, `check_intent`, `check_recording`; Kimi body; unit tests -- the dialect
- [x] `kimi_round_trip_test.rs`, fixtures -- `kimi_reasoning_wire_*`, `kimi_body_delta_is_exactly_the_stated_one`, after-goldens, reasoning_content fixture; migrate `max_tokens == 42` -- coverage
- [x] consumers -- grep and record; planted reds; verify; proofs

**Acceptance Criteria:**
- Given the story's nine criteria and its `verify` command, when run, then every filter reports a nonzero count and the kernel diff is empty.

## Implementation Notes

Route is full by size; no subagent tool exists in this harness, so the implementation and each review lens run sequentially in the main session.

Reconciliation against HEAD `c9ee0f63` (story refined at `38c040af`, before 32.2-32.4): `openai.rs` cites unchanged in substance (`plain_applied` at `:153/:210/:222`); 32.2-32.4 touch replay, judge and bench readers, none builds a Kimi body. `ThinkingApplied::On` exists, so no new variant. `known_models.rs` already carries the Kimi grammar (`kimi-k{major}[.{minor}]-pro`, baseline 3.1); the projection reuses it. `rg 'profile_source|EffortNotCarried'` outside the providers crate finds only fixtures built with `"none"` and journal pass-through (`inference_plan.rs`), none Kimi-specific.

Open risk, measured: `parse_openai_response` requires a string `choices[0].message.content`; a Kimi reply cut at the cap with an explicit `null` content is today a `Serde` error before usage is read (an empty string is accepted and reads usage). No checked-in fixture, profile row or design row shows Kimi returning null content on `length`, so the behavior is unreviewed vendor semantics; the story rules the parse out of scope. Recorded as deferred, not fixed.

Consumers (rg `kimi|Kimi` over crates, spirits, xtask): none builds or asserts a Kimi request body except `kimi_round_trip_test.rs` (the `max_tokens == 42` assertion moved to `max_completion_tokens`, because Kimi now sends that field; no OpenAI assertion changed). Confirmed unchanged by the whole-suite runs: `recorded_completion_28_4` (Kimi leg), `provider_review_20_4`, `model_attribution_f1`, `provider_selection_20_4` and the `kimi-shell-intro` cassette (replayed from its record, never rebuilt from the builder), `maos-bin` `main.rs` Kimi registration, `spirit_eval` drivers, `maos-bench` pin table and `intro_baseline_28_4` (names only). Readers of `applied` (`inference_plan.rs`, `cassette_replay.rs`, `distill_eval.rs`) pass the record through; a Kimi call now carries `profile_source` `xtask/model-profiles.toml`, `greedy_applied` false for a requested temperature, and `ThinkingApplied::On`.

The `reasoning_content` test pins existing parser behavior with a new fixture and passes without production changes, so it has no planted red. Commits go through git directly in this worktree because the `commit` helper is bound to the primary checkout.

Planted reds (each restored with `cp` of the saved copy, `git diff --stat` empty after; wall = plant-to-red / restore-to-green): (i) Kimi sends `max_tokens` -> `compatible_wire_uses_kimi_key_and_attribution`, `kimi_body_delta_is_exactly_the_stated_one`, `kimi_reasoning_wire_default_intent_sends_no_effort`, `kimi_reasoning_wire_supported_effort_is_sent` red, 1s/0s; (ii) caller temperature sent -> delta and `kimi_reasoning_wire_temperature_is_omitted_and_recorded` red, 1s/0s; (iii) `Medium` mapped to `high` -> `kimi_reasoning_wire_unsupported_effort_is_not_mapped`, `_refuse_makes_zero_calls`, `_temperature_is_omitted_and_recorded` red, 1s/0s; (iv) refusal dropped -> `kimi_reasoning_wire_refuse_makes_zero_calls` red, 1s/0s; (v) Kimi dialect for every provider -> `kimi_other_providers_keep_chat_bodies` red on the OpenAI golden, 0s/1s; (vi) unresolved Kimi id falls back to a plan -> `kimi_reasoning_wire_unresolved_model_is_refused_before_any_call` red, 0s/1s; (vii) projection levels gain `medium` -> `kimi_plan_matches_the_reviewed_profile` red, 11s/7s. Six or seven plants for six behaviors: (vi) and (vii) are beyond the story's four because no other gate falsifies the unresolved-id refusal or the projection.

## Plan Change Log

## Review Triage Log

### 2026-12-17 -- Review pass
- verdicts: 4 findings -- high 0, medium 1, low 2, false 1, maybe-false 0
- findings:
  - `[medium]` `[defer]` An explicit `null` `content` on a length cut makes the shared parser return `Serde` before usage is read (`""` is accepted); fix deferred: Kimi-only null with `length` as empty text, never `reasoning_content` -- real today for the shared Chat parse; pre-existing and not caused by this change; see `deferred`.
  - `[low]` `[reject]` `Effort::Off` would be recorded `EffortNotCarried` if a Kimi profile ever offered an off switch -- the parity test pins `thinking_off_available` to the profile, so the state cannot occur; guarding it adds a branch for no reachable case.
  - `[low]` `[reject]` `kimi_reasoning_wire_reasoning_content_is_never_the_answer` passes without any production change -- it pins existing parser behavior with the new fixture, as the story asks; no defect.
  - `[false]` `[reject]` Default-intent Kimi bytes changed -- stated delta, reviewed against the before goldens and asserted by `kimi_body_delta_is_exactly_the_stated_one`.

## Design Notes

Goldens are `.txt` files: one header line `# case=<name> provider=<id> model=<id> captured-at=<commit>` then the exact body bytes `serde_json::to_vec` produced. The pinned test strips the header and compares.

`KimiPlan { effort_levels, fixed_sampling, thinking_off_available, thinking_default_on }`; `KIMI_PROFILE_VERIFIED` pinned to the `kimi-pro` entry. Resolution order: thinking, then sampling; `Off` and unsupported efforts are degradations, `Refuse` refuses through `refuse_unsatisfiable`.

## Verification

**Commands:**
- the story's `verify` chain -- expected: every filter nonzero, exit 0
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p maos-providers -p maos-bin -p xtask` -- expected: reds equal the build-start HEAD set
- `cargo fmt --all --check`, `cargo clippy -p maos-providers -p maos-bin --all-targets --locked --offline -- --cap-lints warn` -- expected: clean on added lines
- `git diff --stat c9ee0f63 -- crates/maos-kernel-core` and `check-kernel-baseline` -- expected: empty, pass

## Auto Run Result

Status: built

Summary: a Kimi pin is sent on Chat with `max_completion_tokens`, `reasoning_effort` for `low`/`high`/`max`, and no fixed sampling parameter. Unsupported efforts are recorded, never mapped; `Refuse` refuses before any transport call through the same resolution `check_intent` uses. The `Applied` record carries thinking `On`, the cap sent, the profile path and its `2026-12-15` review date. Other providers' bytes are unchanged.

Files changed:
- `crates/maos-providers/src/openai.rs` -- dialect resolution and body builder; Kimi branch keyed on provider id.
- `crates/maos-providers/src/request_plan.rs` -- Kimi projection, wire-name constants, review date.
- `crates/maos-providers/src/provider.rs` -- model refusal extracted for reuse.
- `crates/maos-providers/tests/kimi_round_trip_test.rs`, `tests/fixtures/kimi_chat_bodies/*`, `tests/fixtures/kimi_reasoning_response.json` -- goldens (before, after, OpenAI), new tests, fixture.
- `crates/maos-bin/tests/request_plan_parity_31_4.rs` -- `kimi_plan_matches_the_reviewed_profile`.

Review: one lens (`quick`), run sequentially in the main session because the harness has no subagent tool. 4 findings: 0 patched, 1 deferred (null-content parse risk, evidence in `deferred`), 3 rejected with the recorded reasons. Follow-up review recommended: false (nothing patched).

Verification (all `env -u CI -u GITHUB_ACTIONS cargo ... --locked --offline`): the story `verify` chain exit 0 with counts 7 (`kimi_reasoning_wire`), 1, 1, 1, 1 (parity), 10 (`recorded_completion_28_4`) and `check-kernel-baseline` exit 0. Whole `maos-providers` 198 passed (188 at build start); whole `xtask` 1399 passed; whole `maos-bin` 2008 passed with the same 10 failing tests in 4 targets as the build-start HEAD (`crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`). `cargo fmt --all --check` clean; clippy on `maos-providers` and `maos-bin` reports nothing on added lines. Kernel crate, its baseline, every `Cargo.toml`, WIT and CI are untouched; `anthropic_wire_goldens_31_4.txt` is unchanged.

Residual risks: the live Kimi wire is verified only against reviewed documentation and fake transports; the vendor page does not say what a supplied fixed parameter does, so the driver omits and records. The null-content parse risk is deferred.

## Review fix round

Findings of the review of `c9ee0f63..HEAD`, all fixed:

- Intent refusal and credential echo (high): `check_intent` of every driver (OpenAI/Kimi, Anthropic, Gemini, Ollama) now runs the same credential-aware `validate_request_model` preflight as `complete` and `check_recording`, so a configured credential equal to the model id gets the identical non-echoing model refusal. The unsatisfiable-intent text no longer carries the model id (fixed label plus the degradation name). A credential-collision test asserts identical, non-echoing refusals and zero transport calls across `complete`, `check_intent`, `check_recording` and `complete_recorded` for Kimi and Gemini; dropping the preflight from the OpenAI `check_intent` turned it red.
- Budget guard order (medium): the guard prepares (subject, effective model, price, liability), runs the driver's intent preflight, and only then reserves, so a locally refused request writes no reservation and consumes no admission or outstanding slot; the release path is removed. The budget witness uses an epoch with exactly one admission, refuses repeatedly, and still admits the next valid request; moving the preflight back after the reservation turned it red.
- Golden capture (low): the live byte comparison uses a counting transport and asserts one POST per case; the eight before goldens are pinned by the SHA-256 of the committed bytes (the pre-cutover builder no longer exists) and the after goldens equal live bytes. No fixture was regenerated.
- Deferral accuracy (low): the null-content item above no longer groups the empty string with `null`.
