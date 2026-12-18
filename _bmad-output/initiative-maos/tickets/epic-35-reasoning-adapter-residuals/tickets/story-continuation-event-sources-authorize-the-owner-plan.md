---
title: 'Continuation event sources authorize the owner'
type: bugfix
ticket: '5'
created: '2026-12-18'
status: built
baseline_revision: 'e64da496a96c6bac0985e26ac9c4795c4198f5bd'
route: oneshot
route_source: auto
risk: high
review: thorough
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** `EventSource::list_events_as` defaulted to an owner-agnostic `list_events`, so a source that forgot to override it served every authenticated owner the same events.

**Approach:** Remove the fallback: `list_events_as(owner, query)` is the only, required, entry point, so each implementer states its own source-side decision. The tracer re-authenticates the owner immediately before each read.

</intent-contract>

## Implementation Notes

Oneshot: about 60 changed source lines in one file plus the migrated and new tests.

- `crates/maos-bin/src/continuation_tracer.rs`: `EventSource` loses `list_events` and the default body; `list_events_as` is required and documented as the source's own decision (single-owner sources check their configured owner, never ignore it). `Tracer::answer` now performs the owner recheck itself, immediately before the read, and returns `Revoked` from there; the check after the loop and before the second request stays.
- Implementers migrated (all of them, found by a workspace grep for `EventSource` and `list_events(`): `Calendar` (single configured owner, refuses others before recording or reading), the `Huge` sources in `continuation_isolation_s8.rs` and `continuation_isolation_s8/vendors.rs`, and the `Revoking` source (each checks the configured owner explicitly).
- Tests (`owner_source_authorization_*`, through the real tracer, Anthropic driver and counting transport, shared registry): two owners each reach the model with only their events and the other owner's marker is absent from both request bodies; an owner the registry authenticates but the source does not recognize gets a fixed `not authorized` error result and no event bytes, an unbound token sends nothing and reads nothing; a grant withdrawn at the source after the first read refuses the second read of the same turn although the registry still authenticates the owner; a single-owner source refuses another owner.
- Existing collision, cross-principal, cross-task, revocation and secrecy tests are unchanged and pass. No wire, golden, cassette or archive byte touched; no new variant (the one removed method has no other caller), zero kernel arms; no budget/reservation path touched, so refusal-before-reservation ordering is covered by the unchanged guard suites.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-bin --test continuation_isolation_s8 owner_source_authorization` -- expected: 5 tests pass
- `cargo test --locked --offline -p maos-bin --doc continuation_tracer` -- expected: 3 doc tests pass (two compile-fail, one positive)
- `cargo test --locked --offline -p maos-bin --lib` -- expected: 146 pass
- `cargo test --locked --offline -p maos-bin` -- expected: only environment reds (stale fixtures, missing cgroup mode, spawned children) and a sibling ticket's in-progress target
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- expected: exit 0

## Review Triage Log

### 2026-12-18 — Review pass
No review subagent tool was available in this run; the quick, edge-case and rules lenses were executed sequentially by the builder against the diff since the baseline.
- verdicts: 1 finding — high 0, medium 0, low 1, false 0
- findings:
  - `[low]` `[defer]` A source's own error text is forwarded to the model unchanged (existing behavior); the contract now says it must be fixed and carry nothing the source holds, but the tracer does not enforce it beyond the size cap.

## Planted Reds

Count: 4 (one per new test's fix; each restored with `cp` from a saved copy and confirmed with `cmp`).
- P1 source grant ignored (`granted = true` in the two-owner source): red `..._an_owner_the_source_does_not_recognize_gets_nothing`, `..._a_grant_withdrawn_at_the_source_...` (2 failed, 2 passed).
- P1b source filter ignores the owner: red `..._two_owners_each_reach_the_model_...`, `..._a_grant_withdrawn_...` (2 failed).
- P2 `Calendar` owner check removed: red `..._a_single_owner_source_checks_its_configured_owner` (1 failed, 3 passed).
- P3 tracer recheck at the read removed: red `isolation_a_token_revoked_while_the_model_answers_runs_no_operation`, `isolation_the_owner_is_checked_before_each_operation_...`, vendor variant (3 failed, 19 passed in the `isolation_` filter).
The removed trait default cannot be planted: a source without the method no longer compiles.

## Auto Run Result

Status: built

- Summary: the owner-agnostic fallback is gone; every event source states its own owner decision; the tracer rechecks the owner at the read itself; two-owner isolation is proven through the tracer and model transport.
- Files: `crates/maos-bin/src/continuation_tracer.rs`; `crates/maos-bin/tests/continuation_isolation_s8.rs`, `.../continuation_isolation_s8/vendors.rs`, `.../support/continuation_world.rs`; this plan.
- Review: 1 finding, deferred (see log).
- Follow-up review recommendation: false.
- Verification: filter 4 passed; `--test continuation_isolation_s8` 34 passed; `--test continuation_replay_s8` 22 passed; `--lib` 146 passed; `-p maos-bin` 2096 passed, 16 failed in 7 targets, none touching continuations: `crypto_provider_20_13`, `crypto_real_boot_20_13`, `crypto_real_shell_20_13`, `assertion_scope_23_2` (stale fixture binary), `spawned_scope_17_3c` (missing `MAOS_17_2_CGROUP_MODE`), `wasm_skill_authoring_20_8`, `worker_terminal_facts_17_7` (T3 sandbox setup), plus `anthropic_effort_truth_35_3` (sibling ticket 35.3, in progress); `check-kernel-baseline` PASSED (29349); `cargo fmt --all --check` exit 0; kernel diff since baseline empty.
- Residual risks: the whole-`maos-bin` failing-test-name comparison against a clean baseline is in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.

## Review fix round 2

Measured: filter 5 passed; `--doc continuation_tracer` 3 passed; `continuation_isolation_s8` 35 passed; `continuation_replay_s8` 22 passed. The whole-`maos-bin` failing-test-name comparison is in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| Source error was a free-form `String` forwarded to the model | `EventSourceError` (`NotAuthorized`, `Unavailable`, `InvalidQuery`), closed and data-free; the tracer tells the model `wire_text()` of the kind, `unknown tool` for an unknown call; every implementer migrated (`Calendar`, `OwnerEvents`, `Revoking`, both `Huge`) | `owner_source_authorization_a_source_failure_reaches_the_model_only_as_its_fixed_text` (exhaustive kind match; each kind's text equals the earlier fixed string; each kind through tracer, driver and transport) | `Unavailable` text altered: that test red (1 failed, 4 passed) |
| An owner-agnostic source must not be able to implement the trait | doc tests on `EventSource`: an empty impl and a legacy `list_events`-only impl are `compile_fail`; the same source with `list_events_as` compiles. `maos-bin` has a lib target, and the doc tests ran (3 passed); `compile_fail` proves only that compilation fails, not why, so the positive twin shows nothing else in the snippet is wrong | the three doc tests | default body added to `list_events_as`: the empty-impl compile-fail doc test red (1 failed, 2 passed) |
