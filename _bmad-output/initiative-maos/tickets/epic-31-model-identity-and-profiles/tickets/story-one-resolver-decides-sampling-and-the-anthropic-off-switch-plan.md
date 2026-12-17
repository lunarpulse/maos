---
title: 'One resolver decides sampling and the Anthropic off switch'
type: refactor
ticket: '4'
created: '2026-12-17'
status: built
baseline_revision: '284196716668b8fa08847a1060e58a3076cc7dc9'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: []
deferred:
  - summary: >-
      The container image size after linking the compact projection was not measured locally.
    evidence: |-
      AC7 needs the measured image to fit the unchanged 140,022,361 B cap (151,648 B headroom at 31.3 close). The full resolver is not linked into the runtime; the projection is a ~150-line table and parser in maos-providers, which the host already links. Only the hosted CI image measurement can settle it.
    location: >-
      crates/maos-providers/src/request_plan.rs
    severity: medium (unverified)
---

<intent-contract>

## Intent

**Problem:** The Anthropic driver decides "omit `temperature`" and "send `thinking: {type}`" from three exact-id stop-gaps (`NO_SAMPLING`, `accepts_sampling`, `thinking_off`) that duplicate, and can drift from, the reviewed profile data 31.3 landed; the judge's `judge_temperature_applied` provenance asks one of them separately.

**Approach:** Pin today's wire bytes as goldens first, then replace the stop-gaps with one resolution over the profile facts (a compact request-plan projection in `maos-providers`, parity-checked against the full resolver in `maos-bin`) that both the request builder and the judge provenance ask. No admitted request body changes.

## Boundaries & Constraints

**Always:** Every admitted Anthropic request body stays byte-identical. Goldens come from pre-cutover code and are committed before the cutover. Unresolvable ids keep today's behavior (requested temperature kept, no `thinking`). The driver sends an off switch only where it does today (Sonnet >= 5.5 `between_tools`, Haiku >= 5.5 `disabled`). Every verify exit runs at least one test.

**Never:** No `Applied`/intent contract, response or cassette schema, sidecar/report schema change (Epic 32 / 32.2); no unknown-id refusal or resolved-facts diff (31.5); no change to default models, pins, prices, `model-currency.toml`, CI, image cap, kernel, WIT, new dependency or feature; `maos-providers` gains no TOML parser; other providers' builders untouched; no live call.

</intent-contract>

## Code Map

- `crates/maos-providers/src/anthropic.rs` -- stop-gaps (l.170-205) and `build_request_body`; cut over.
- `crates/maos-providers/src/request_plan.rs` -- NEW compact projection: id grammar + per-family version steps.
- `crates/maos-providers/src/model_profiles.rs`, `xtask/model-profiles.toml` -- full resolver and data (read-only here).
- `crates/maos-bench/src/distill_eval.rs:529` -- judge provenance call site.
- `crates/maos-providers/tests/anthropic_5_5_live_leg_correction.rs` -- add byte-golden test; rewrite forward-inheritance assertions.
- `crates/maos-bin/tests/eval_distill_18_3.rs:355-360` -- existing provenance assertions; add replay proof.
- `xtask/model-currency.toml` -- Anthropic `allowed` list that defines the golden case set.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-providers/tests/{anthropic_5_5_live_leg_correction.rs,fixtures/anthropic_wire_goldens_31_4.txt}` -- capture byte goldens from pre-cutover code and add the comparing test; commit before any resolver change -- AC1
- [x] `crates/maos-providers/src/request_plan.rs`, `lib.rs`, `anthropic.rs` -- compact projection; builder and `temperature_applied` use it; delete `NO_SAMPLING`, `base_id`, `accepts_sampling`, `thinking_off` -- AC2, AC3
- [x] `crates/maos-providers/tests/model_resolver_s3b.rs` -- resolver cases for admitted and old-`NO_SAMPLING` ids, unknown/future ids -- AC3, AC6, AC8
- [x] `crates/maos-bin/tests/request_plan_parity_31_4.rs` -- parity of the projection against the full resolver for declared ids, version boundaries, sampled future ids and the reviewed driver-sends rule -- AC7
- [x] `crates/maos-bench/src/distill_eval.rs`, `tests/judge-config.toml` comment -- provenance from the same resolution -- AC4
- [x] `crates/maos-bin/tests/eval_distill_18_3.rs` -- replay path emits the same boolean for the pinned judge; unresolvable judge model stays `true` -- AC4, AC5
- [x] `crates/maos-providers/tests/anthropic_5_5_live_leg_correction.rs` -- rewrite the assertions for ids that now resolve by forward inheritance, with the reason -- AC6

**Acceptance Criteria:**
- Given the 8 acceptance criteria of the story file, when the Verification commands run, then each passes with a nonzero test count.

## Implementation Notes

- Route: full by estimate (>100 lines, 7 files). This harness exposes no subagent tool, so the build ran in the main session and each review lens ran sequentially; recorded because the workflow asks for subagents.

- Commits: goldens first (`9afb226b`, captured from the pre-cutover driver and passing on it: 22 tests in the target), then the cutover (`9d046be2`), then a comment patch from review (`1a0410a9`). Goldens: 27 ids (the 14 allowed, a `-20261001` spelling of each undated one, `claude-opus-4-5` undated) x `0.0`/`0.25`/none x `max_tokens` 8 and 32000 = 162 byte-exact lines; 24 carry `thinking` (Sonnet 5.5 and Haiku 5.5 spellings only).
- Decision: the projection is a table plus a small id parser in `crates/maos-providers/src/request_plan.rs` (no TOML parser, no full-resolver link); `maos-bin`'s `request_plan_parity_31_4` checks it against `ModelProfiles::resolve` for declared ids, every boundary and its predecessor, sampled majors 1-99 and minors 0-100, snapshot and malformed spellings, and pins the reviewed "driver sends the switch only for Sonnet and Haiku from 5.5" rule. `accepts_sampling` is replaced by `anthropic::temperature_applied`; `distill_eval` calls it.
- Decided regression (AC3): `claude-mythos-*` and `claude-mythos-preview` have no profile family. The stop-gap docs cite the thinking page list only, which gives no thinking, output-cap, effort or continuation facts the profile requires, so no entry was invented. They now resolve to nothing and keep the requested temperature; none is admitted, so no admitted byte changes. A reviewed mythos family would restore the omission.
- AC6 discrepancy: the story lists `claude-fable-6` as unresolvable, but the `claude-fable-{major}` grammar parses it and the fable baseline is 5.0, so it inherits the family facts. It, `claude-sonnet-5-6`, `claude-sonnet-5-50`, `claude-haiku-5-6` and `claude-opus-5-6` moved from the keep-temperature test to `ids_that_resolve_only_by_forward_inheritance_follow_the_family_facts`. Sonnet 5.6+ and Haiku 5.6+ also send their family's switch, as the rule applies from 5.5. None is admitted.
- Replay (AC5): `eval_distill_18_3` now asserts `judge_temperature_applied == false` on the seed replay, the live-recording replay and the recording's sidecar; no schema change.
- Planted red (proof contract), in place with the file copied aside and restored by copy, `git diff` clean afterwards: plant 1 flipped Sonnet 5.0 to keep temperature in `request_plan.rs`; red in `anthropic_5_5_live_leg_correction` (`admitted_request_bodies_match_the_goldens_byte_for_byte`: `claude-sonnet-5 t=0.0 max_tokens=8` gained `"temperature":0.0`; `sampling_parameters_are_omitted_for_the_documented_models`), restore by `cp`, green 23 passed; whole cycle about 1.3 s with an incremental build. Plant 2 dropped the Haiku 5.5 `disabled` switch; red in `model_resolver_s3b` (3 of 4 failed, `thinking_off: None` vs `Some("disabled")`), restore by `cp`, green 4 passed; red 406 ms, green 393 ms. Two plants for three ACs (1, 2 and 3) because cargo stopped at the first failing target in plant 1 and the resolver target needed its own red.
- Not run: `cargo run -p xtask -- prepush`, hosted CI and the hosted image measurement (no push in this run).

## Plan Change Log

## Review Triage Log

### 2026-12-17 — Review pass
- verdicts: 4 findings — high 0, medium 0, low 2, false 1, maybe-false 1
- findings:
  - `[low]` `[patch]` The documented reason for the two switch values (Sonnet 5.5 rejects `disabled`; Haiku 5.5 accepts it at effort `high` or below) was lost with `thinking_off` — comment restored beside the table steps in `request_plan.rs` (`1a0410a9`).
  - `[maybe-false]` `[defer]` Image size with the projection linked is unmeasured locally (AC7) — a ~150-line table in a crate the host already links, no full-resolver link; only the hosted image measurement settles it (recorded under `deferred`, if-true severity medium).
  - `[low]` `[reject]` `claude-mythos-*` lose temperature omission (AC3) — unadmitted ids, no reviewed facts to build a profile family from; listed as a decided regression in Implementation Notes as AC3 allows; unlikely to be met (no pin may name them) and the fix would invent unreviewed profile facts.
  - `[false]` `[reject]` The story's AC6 names `claude-fable-6` as unresolvable but it resolves by forward inheritance — the story's own rule ("ids that resolve only by forward inheritance follow the family facts") decides it and the assertion moved with the reason recorded; no admitted byte differs and the goldens pass, so no code defect.

## Auto Run Result

Status: built

- Summary: the three Anthropic stop-gaps are replaced by one compact request-plan projection (`request_plan::anthropic`) that the request builder and the judge provenance (`anthropic::temperature_applied`) both ask; every admitted request body is byte-identical to goldens captured before the cutover.
- Files changed: `crates/maos-providers/src/request_plan.rs` (new projection and id parser), `crates/maos-providers/src/anthropic.rs` (stop-gaps removed, builder and `temperature_applied` use the plan), `crates/maos-providers/src/lib.rs` (module), `crates/maos-bench/src/distill_eval.rs` (provenance call), `tests/judge-config.toml` (comment names the new function), `crates/maos-providers/tests/anthropic_5_5_live_leg_correction.rs` and `tests/fixtures/anthropic_wire_goldens_31_4.txt` (byte goldens; forward-inheritance assertions rewritten), `crates/maos-providers/tests/model_resolver_s3b.rs` (new resolver target), `crates/maos-bin/tests/request_plan_parity_31_4.rs` (new parity target), `crates/maos-bin/tests/eval_distill_18_3.rs` (replay provenance assertions).
- Review: quick lens run sequentially in the main session (no subagent tool in this harness). 4 findings: 1 patched (low), 1 deferred (image size, unverified medium), 2 rejected (mythos regression as decided; fable-6 story discrepancy resolved by the story's own rule).
- Follow-up review recommended: false (no high patched, no medium patched).
- Verification (all with `env -u CI -u GITHUB_ACTIONS`, `--locked --offline`, exit 0): `-p maos-providers --test anthropic_5_5_live_leg_correction` 23 passed; `-p maos-providers --test model_resolver_s3b` 4 passed; `-p maos-bin --test eval_distill_18_3` 42 passed; `-p maos-bin --test request_plan_parity_31_4` 2 passed; whole `-p maos-providers` suite green; `-p maos-bin --test manifest_model_pin_s1` 13 passed.
- Residual risks: hosted image measurement and CI matrix not run; the projection and the profile file are two places to edit, guarded by the parity test; Sonnet and Haiku 5.6+ inherit the 5.5 switch rule.

## Design Notes

- Profile facts do not say what the driver sends (Opus 5 and Sonnet 5 list a `guaranteed` switch the wire never carries). The compact projection therefore carries `thinking_off` explicitly, and the maos-bin parity test pins the reviewed rule (sent only for Sonnet and Haiku at >= 5.5) while checking every other fact (omission == `non-default-rejected`, sent value == profile off value, resolvable == resolvable).
- Mythos ids have no profile family and no reviewed facts here; they become unresolvable (temperature kept), a decided regression for ids that are not admitted.

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction` -- expected: pass, nonzero count
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p maos-providers --test model_resolver_s3b` -- expected: pass, nonzero count
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p maos-bin --test eval_distill_18_3` -- expected: pass, nonzero count
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4` -- expected: pass, nonzero count

## Review fix round

- Parity test now compares the sampling decision and driver-sent off switch against the full resolver for every literal Anthropic declaration and every exact `[[models]]` entry (including `claude-opus-4-5-20251101` and `claude-haiku-4-5-20251001`), not only that they resolve.
- `request_plan_parity_31_4` added to ticket 4's `verify` in `tickets.toml`.
- Ticket refs and the obsolete list identifier removed from new source comments (`request_plan.rs`, `model_resolver_s3b.rs`, `anthropic_5_5_live_leg_correction.rs`, `eval_distill_18_3.rs`, the parity test).
- New `an_unresolvable_anthropic_judge_keeps_temperature_applied_true` in `eval_distill_18_3.rs` covers an unresolvable Anthropic judge at the verdict-sidecar and result-line boundary; the record helper gained a workspace parameter for it.
