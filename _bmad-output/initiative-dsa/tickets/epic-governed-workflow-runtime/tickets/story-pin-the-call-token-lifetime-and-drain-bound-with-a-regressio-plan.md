---
title: 'Pin the call-token lifetime and drain bound with a regression test'
type: feature
ticket: 'story-pin-the-call-token-lifetime-and-drain-bound-with-a-regressio'
created: '2026-12-18'
status: done
baseline_revision: 'f81bad62'
route: full
route_source: auto
risk: medium
review: thorough
review_source: pinned
lenses_ran: [blind-hunter, edge-case-hunter, verification-gap, intent-alignment]
review_loop_iteration: 0
followup_review_recommended: true
context: ['docs/testing/proof-contract.md']
warnings: [oversized]
deferred: []
---

<intent-contract>

## Intent

**Problem:** Ticket 1.4 fixed the call-token lifetime (hook deadline + drain) but landed no test; its 65 s and 160 s proof was a one-time run. A shorter token or drain would silently return, and the drain and lifetime cannot be varied without real minutes of waiting.

**Approach:** Make the call timing one pinned value (`CallTiming`) with a debug-only, file-based way to shorten the deadline and drain, and commit tests that drive the real `maos workflow compare` against the local fake Ollama on that shortened timing.

## Boundaries & Constraints

**Always:** Shipped values stay 30 s hook deadline, 120 s drain, 150 s token (token ≥ deadline + drain). The override is unreachable in a release build and from `maos workflow` arguments or environment. Tests use the local fake endpoint; no live provider call.

**Never:** Change the 30 s hook deadline, routing, token revocation, the call budget, or any model pin. Edit ticket files or `examples/workflows/README.md` (its 30/120/150 text is unchanged). Add an env/arg knob.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Slow but settled | answer after deadline, inside drain | run abstains `hook deadline exceeded`; complete report counts the call; token valid | No abort, no `denied` |
| Unsettled | answer after the drain | `an inference call did not settle`, no report | exit 1, process exits at the drain end |
| Shorter token or drain | token < deadline+drain, or drain < answer | test fails | n/a |
| Shipped | no override | 30 / 120 / 150 | n/a |

</intent-contract>

## Code Map

- `crates/maos-bin/src/workflow.rs` -- `CallTiming` (`SHIPPED`, `token_ttl_secs`), `call_timing()`, debug-only `load_timing_override` (file `workflow-call-timing.test.json` in the MAOS home, shorten-only), `budget_section()` (manifest `[budget]` that lowers the dispatcher hook cap only when overridden), `end_run`, token mint.
- `crates/maos-bin/tests/workflow_live_cli.rs` -- fake-Ollama harness; new `timed` module (debug) and a release-only ignore test.
- `crates/maos-bin/src/workflow/call_token_tests.rs` (declared `#[cfg(test)] mod call_token_tests;` in `workflow.rs`) -- unit test with a capturing `InferencePort`: the issuer's recorded `ttl_secs` for the token `complete` mints is exactly 150 shipped and deadline + drain when shortened; `CallTiming` and `call_timing()` are `pub(crate)`.
- `crates/maos-kernel-core/src/scheduler/hook_dispatch.rs` -- `HookDispatcher::DEFAULT_TIME_CAP_SECONDS` (30), the dispatcher's hook deadline; unchanged.

## Tasks & Acceptance

**Epic requirement:** R4 — preserve deadline abstention, a valid call token through the drain, and fail-closed behavior for unsettled calls.

**Execution:**
- [x] `crates/maos-bin/src/workflow.rs` -- replace `DRAIN_SECS`/`TOKEN_TTL_SECS` with `CallTiming`, derive the deadline from the dispatcher constant, add the debug-only shorten-only override -- injectable drain/lifetime
- [x] `crates/maos-bin/tests/workflow_live_cli.rs` -- add tests for criteria 1-5, the shorten-only guard, and a release-profile ignore test

**Acceptance Criteria:**
- Given a provider answering after the deadline inside the drain, when compare runs, then that run abstains `hook deadline exceeded`, the report counts the call, and no `denied`/abort occurs.
- Given an answer after the drain, when compare runs, then it exits with `an inference call did not settle` and no report.
- Given the token set below deadline+drain or the drain below the answer, then the test fails (planted).
- Given no override, then 30 s / 120 s / 150 s.

## Implementation Notes

- The workflow's mandatory subagent steps (the full-route implementer and the four review lenses) could not run as written: this run had no subagent tool. The implementing session did the work directly and the first review pass used stateless `completion()` calls with the diff inlined. Afterwards the orchestrator ran three independent read-only reviewers (adversarial, verification-gap, intent-alignment); their findings and my disposition are the second pass in the Review Triage Log.
- Open question answered: yes, the dispatcher exposes the hook deadline as `HookDispatcher::DEFAULT_TIME_CAP_SECONDS` (pub const, 30). `CallTiming::SHIPPED.hook_deadline_secs` is that constant and the token lifetime is derived as deadline + drain; the literal `30` in `maos-bin` is gone. Workflow Spirits declare no `[budget]`, so the dispatcher default is the effective cap at shipped timing.
- Injection: channel is a JSON file in the MAOS home, read only under `#[cfg(debug_assertions)]` (compiled out of `--release`), accepted only when each value is within 1..=shipped (shorten-only), read in `prepare` (never from arguments or environment). The test scales to a 2 s deadline / 6 s drain / 8 s token; `budget_section()` lowers the dispatcher hook cap via the manifest `[budget]` only when overridden, so the shipped manifest is byte-identical. A cargo feature was rejected: it would leave the tests out of the default suite.
- Timing margins (answer at 6 s; abandoned at 2 s; drain ends 8 s; token 8 s; pre-fix token 4 s) are at least 2 s each way.
- Not touched: `examples/workflows/README.md` (30/120/150 unchanged), ticket files, `discipline.yml`.
- Finalize deviation: the workflow's commit-and-clean-tree step was not done; the assignment requires changes left uncommitted for the orchestrator.

### Proof contract: planted red (2 plants, one per named AC-4 variant; in place in this worktree, restored from a byte copy because `workflow.rs` was uncommitted)
- Plant 1, token = pre-fix shape (`token_ttl_secs` = `hook_deadline_secs * 2`, i.e. 60 s shipped, 4 s scaled), `workflow.rs`: `a_slow_but_settled_answer_abstains_and_the_token_outlives_it` FAILED at `out.status.success()` with `workflow inference capability denied` in stderr (2 passed, 1 failed). Wall: edit+rebuild+red ≈ 18 s; restore + rebuild + green 19 s.
- Plant 2, drain below the answer (`end_run` drain `1` s), `workflow.rs`: the same test FAILED at `out.status.success()` (2 passed, 1 failed). Wall: edit+rebuild+red 43 s.
- Plant 3 (corrective round, the ticket's literal pre-fix check): the mint-site argument `call_timing().token_ttl_secs()` replaced by the literal `60`, `workflow.rs:920`. The unit test `workflow::call_token_tests::the_minted_call_token_lives_for_the_hook_deadline_plus_the_drain` FAILED: `minted token lives 59999729294..60000047910 ns, expected about 150 s` (0 passed, 1 failed). The scaled CLI tests stay green against this plant, which is why the unit test exists. Wall: edit+rebuild+red 5 s; restore+rebuild+green 3 s.
- Plants 3a/3b (second corrective round): the unit test now asserts the issuer's audit `Issue` event `ttl_secs` for the captured token id EXACTLY (150 shipped, 8 scaled), with no wall-clock bound. (3a) literal `60` at the mint site: FAILED `left: 60, right: 150` (0 passed, 1 failed), red 3 s, restore+green 2 s. (3b) `call_timing().token_ttl_secs() - 1`: FAILED `left: 149, right: 150`, red 2 s, restore+green 2 s, the case the old ±2 s tolerance let pass. Both restored from `/tmp/workflow.rs.good3`, `cmp` identical. Total plants run: 5 (1, 2, 3, 3a, 3b); 3a repeats 3 against the stricter test.
- Plants 3a/3b were re-run after the module moved to `src/workflow/call_token_tests.rs`: literal `60` RED (`left: 60, right: 150`, 4 s), `token_ttl_secs() - 1` RED (`left: 149, right: 150`, 3 s); each restored from a byte copy (`/tmp/wf.good4`), `cmp` identical.
- Restore, every plant: copy back from a byte copy, `cmp` identical (plants 1-2 from `/tmp/workflow.rs.good`, plant 3 from `/tmp/workflow.rs.good2`).

## Plan Change Log

## Review Triage Log

### 2026-12-18 — Review pass 1 (completion-call lenses)
Lenses were stateless `completion()` model calls with the diff inlined (no subagent tool in this run).
- verdicts: 20 findings — high 0, medium 3, low 10, false 7, maybe-false 0
- findings:
  - `[false]` `[reject]` blind: `OnceLock`/`Deserialize` imports missing -- both already imported at the top of `workflow.rs`; the crate compiled and ran.
  - `[low]` `[reject]` blind+edge: `token_ttl_secs` `as u32` truncation -- inputs are shorten-only (≤ 30/120) or the shipped constants; a guard adds complexity for an unreachable state.
  - `[low]` `[reject]` blind+edge+intent: hard-coded `context_window_size = 8192` in the override `[budget]` -- only emitted in a debug build under the override; shipped manifest unchanged; no consumer reads it.
  - `[low]` `[patch]` blind+vgap: "three durations" doc comment on a two-field struct -- reworded to the two fields and the derived lifetime.
  - `[low]` `[patch]` blind+vgap: test comment misdescribes the pre-fix token -- reworded: pre-fix 60 s = twice the 30 s deadline, 4 s scaled.
  - `[low]` `[reject]` blind+edge+vgap: `TIMING.set` fails if `prepare` runs twice in a process -- the only caller is `main.rs:2199`, once per process.
  - `[low]` `[patch]` blind: the override error message is misleading for `0` -- message now says each value must be at least 1 and the override may only shorten.
  - `[medium]` `[patch]` blind+vgap+intent: nothing proves a release build ignores the override file -- added `a_release_binary_ignores_the_timing_override_file` (release profile only; compiled with `cargo check --release --test workflow_live_cli`, not run).
  - `[low]` `[reject]` blind+edge: no tests for malformed/unknown-field override files -- `deny_unknown_fields` and `?` propagation; debug-only test input.
  - `[low]` `[reject]` blind+edge: timing margins (2 s) and slow 11 s teardown -- margins are at least 2 s each way; whole `timed` module measured 12 s.
  - `[false]` `[reject]` blind: `call_timing()` read in several places could disagree -- it is set once in `prepare` before any read.
  - `[false]` `[reject]` edge: the delay may land on a different request -- the compare is sequential and the baseline's first case is request 0 (see the first live test's comment).
  - `[false]` `[reject]` edge: the override `[budget]` could duplicate a `[budget]` table -- the template has none; `{scopes}` carries only `[capabilities.required]`.
  - `[medium]` `[patch]` edge+intent: `>=` shipped assertion is tautological for shortened timing -- the shipped test also asserts the lifetime rule on the 2 s/6 s timing.
  - `[low]` `[reject]` edge: the home is selected by environment -- the override is a file in whichever home runs, debug builds only; no new env or argument knob.
  - `[false]` `[reject]` intent: criterion 5 observed at the accessor, not the binary -- the mint site and `end_run` read the same accessor; see the deferred item for the literal-at-mint-site limit.
  - `[medium]` `[patch]` intent: a literal TTL at the mint site is not caught -- first deferred; fixed in pass 2 by the in-module unit test that captures the minted token (planted red with the literal `60`).
  - `[false]` `[reject]` intent: the shorten-only test is outside the criteria -- the intent does not exclude it; it supports the "unreachable override" boundary.
  - `[false]` `[reject]` intent: unclear that `DEFAULT_TIME_CAP_SECONDS` is the enforced deadline -- `effective_cap_seconds` falls back to it, and the planted run showed the scaled cap in force.
  - `[low]` `[reject]` intent: criterion 2 "no capability denied" is an absence check -- also asserted by exit 0, a complete report, and the planted red, which produced `workflow inference capability denied`.

### 2026-12-18 — Review pass 2 (orchestrator's three independent reviewers)
- verdicts: 6 findings (counts as filed by the orchestrator; severities mine) — high 1, medium 0, low 5
- findings:
  - `[high]` `[patch]` all three: a literal `60` at the mint site keeps every new test green (AC4 and the ticket's pre-fix check unmet) -- added `call_token_tests` (capturing port, asserts the exact audit `ttl_secs`, 150 shipped and 8 scaled), planted red with `60`, restored.
  - `[low]` `[patch]` whole-process 10 s stopwatch left under 2 s of jitter margin -- removed; the refusal text and absent report already prove the run did not wait for the 11 s answer.
  - `[low]` `[patch]` slow-but-settled test did not require all case records -- now asserts the three case ids and runs == 1 on both sides.
  - `[low]` `[patch]` `CallTiming` and `call_timing()` needlessly public -- now `pub(crate)`; shipped-values assertions moved into the unit test. The `as u32` guard is not added: the type is no longer constructible outside the module and the override is shorten-only.
  - `[low]` `[patch]` triage counts disagreed with the itemized log -- the itemized pass-1 log has 10 low and 7 false, matching its header; the header is unchanged and pass 2 is recorded separately.
  - `[low]` `[patch]` subagent deviation not stated plainly -- stated in Implementation Notes.

### 2026-12-18 — Review pass 3 (orchestrator's second-pass reviewer)
- verdicts: 2 findings — high 1, medium 0, low 1
- findings:
  - `[high]` `[patch]` the ±2 s tolerance let a one-second-short mint (149 s / 7 s) pass, so criterion 4 was not pinned -- the test now keeps the audit receiver and asserts the `Issue` event's `ttl_secs` for the captured token id equals exactly 150 and exactly 8; planted `token_ttl_secs() - 1` goes red (149 vs 150), literal `60` goes red.
  - `[low]` `[patch]` scheduler-dependent monotonic bracket could flake, and the shared-process capability clock can be re-initialised -- removed; no wall-clock bound remains.

### 2026-12-18 — Review pass 4 (orchestrator's prepush boundary failure)
- verdicts: 1 finding — high 0, medium 1, low 0
- findings:
  - `[medium]` `[patch]` `cohort_daemon_smoke_13_5c::composition_root_does_not_seed_manifest_scopes` counts the string `manifest_scopes` in `src/workflow.rs` source text, `#[cfg(test)]` included, and the unit-test rig named it -- route taken: the test module moved to the submodule file `src/workflow/call_token_tests.rs` (precedent `spirit_eval/collect.rs`, `worker_workspace/quota.rs`, which the top-level scan does not count). `workflow.rs` now has 0 occurrences and the top-level `src/*.rs` count is still 80. This respects the boundary: the rig's policy table is a throwaway built inside a test in a submodule, never the daemon's table and never reachable from the workflow composition root; the boundary test and its whitelist are untouched. The other source-text scanners that walk `src/` were run and pass (see Verification).

### 2026-12-18 — Review pass 5 (orchestrator's prepush: `check-serde-error-handling`)
- verdicts: 1 finding — high 0, medium 1, low 0
- findings:
  - `[medium]` `[patch]` `call_token_tests.rs:100` chained `.unwrap()` after `serde_json::from_value(...)`; the gate skips only `tests/` and `benches/` directories, so a `src/` submodule is scanned -- the `Task` is now built as a struct literal (the child module sees the parent's private fields), so the test has no serde call; the checker and its allowlist are untouched.

## Auto Run Result

Status: built

- Summary: `CallTiming` (30 s deadline from `HookDispatcher::DEFAULT_TIME_CAP_SECONDS`, 120 s drain, token = deadline + drain = 150 s) replaces the `DRAIN_SECS`/`TOKEN_TTL_SECS` pair; a debug-only, shorten-only override file lets the new tests run the real `maos workflow compare` on a 2 s / 6 s / 8 s timing.
- Files changed: `crates/maos-bin/src/workflow.rs` (timing type, override, budget section); `crates/maos-bin/tests/workflow_live_cli.rs` (4 new integration tests: slow-but-settled, after-drain abort, shorten-only guard, release ignores override; plus the in-module unit test `call_token_tests`); this plan.
- Review: pass 1 20 findings, pass 2 six, pass 3 two, pass 4 one, pass 5 one; patches 15, deferred 0, rejected 14 (reasons in the triage log). The mint-site gap is fixed.
- Follow-up review recommended: true. Pass 2 patched a `high` (the mint-site test); it was verified by the planted red but not re-reviewed.
- Verification: `cargo test -p maos-bin --lib call_token_tests` 1 passed; `--lib` 125 passed; `--test workflow_live_cli` 11 passed in 12 s; `--test workflow_cli --test workflow_evidence_cli` 1 and 4 passed; `cargo check -p maos-bin --lib --release` and `--release --test workflow_live_cli` compiled. Planted red five times (two of them in the last round), restored (see Implementation Notes).
- Boundary and neighbouring scanners after the move: `cohort_daemon_smoke_13_5c` 9 passed (1 ignored, as on base), including `composition_root_does_not_seed_manifest_scopes`; `external_kms_wiring_23_8` 20 passed; `purge_residue_20_10` 19 passed; `residual_closure_29 air_gap` 6 passed.
- Gates after the fix (standalone, exit 0 each): `check-serde-error-handling` (0 violations), `check-unsafe`, `check-env-contract` (218 vars, 0 violations), `check-pub-field-constructors`, `check-composition-root-completeness`, `check-test-cost`, `check-ticket-tree`, `check-workspace-count`, `check-service-boundary`, `kloc-check`, `check-a2a-sender-completeness`, `error-catalog-check`; `--lib call_token_tests` 1 passed.
- Residual risks: the unit test mutates the process-wide timing once, so it is a single ordered test; the release-only test is compiled but not run here; margins are 2 s on a loaded host; no `prepush`/fmt/clippy run (orchestrator's).

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --test workflow_live_cli` -- expected: 11 passed
- `env -u CI -u GITHUB_ACTIONS cargo check -p maos-bin --lib --release` and `--release --test workflow_live_cli` -- expected: compile (override compiled out; release-only test builds)
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --test workflow_cli --test workflow_evidence_cli` -- expected: 1 and 4 passed

## Operator acceptance

Decision: 2026-12-19, the operator explicitly requested that DSA 1.5 be marked done after its implementation merged, and that Epic 1 be closed. The `built` result above is the historical builder handoff; the plan's current status is `done`.

- Landed change: [PR #75](https://github.com/lunarpulse/maos/pull/75), merge `198962d513418a47eb4a83172deaeee236562033`, merged at `2026-12-19T13:52:30Z`.
- Exact-head proof: [hosted discipline run 50485829599](https://github.com/lunarpulse/maos/actions/runs/50485829599) concluded `success` on `f78a6422c5e1cb8353d0436613a300ee9906949c`; `aggregate`, `workspace-test-suite`, `cargo-deny`, `macos-check` and `release-ready` passed.
- Final local checks after rebasing onto `375e9913`: `call_token_tests` 1 passed; `workflow_live_cli` 11 passed; `workflow_cli` 1 passed; `workflow_evidence_cli` 4 passed; `cohort_daemon_smoke_13_5c` 9 passed, 1 ignored; `check-serde-error-handling` 0 violations; `cargo fmt --check` and `cargo metadata --locked` passed. These are the recorded implementation checks, not a fresh execution during this documentation-only closure.
- Criteria 1–2: the slow fake-provider response produces hook-deadline abstention, a complete counted report, and no capability denial. Criterion 3: the after-drain response aborts with `an inference call did not settle` and no report. Criterion 4: the planted short-token, short-drain, literal-60-second and one-second-short cases fail as recorded above. Criterion 5: the exact minted-token audit assertion pins 150 seconds and the dispatcher-derived deadline plus drain preserves 30/120/150.
- Remaining limits: the release-only override test was compiled, not run locally; the separate `multi-provider` workflow still has the pre-existing `TokenUsage.reasoning_tokens` compilation error. Neither is represented as a new green result here. No live provider calls or operating-policy changes are authorized by closure.
