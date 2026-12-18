---
title: 'Cassette recordings reject inconsistent observations'
type: bugfix
ticket: '2'
created: '2026-12-18'
status: built
baseline_revision: 'e64da496a96c6bac0985e26ac9c4795c4198f5bd'
route: oneshot
route_source: auto
risk: medium
review: quick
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

**Problem:** The recorder writes `reasoning_tokens` as published by the driver. When it exceeds the billed output tokens, the v2 reader refuses the entry, so a successful live recording yields an unreadable cassette. Separately, the recording wrapper answers `check_intent` for itself only, so the budget guard reserves spend for a request its wrapped driver refuses locally.

**Approach:** Validate each entry with the reader's own per-entry check before it is appended, and refuse the reply with a fixed error when it fails. Make the recording wrapper's `check_intent` run its local checks and then the wrapped driver's, so refusal precedes the reservation.

</intent-contract>

## Implementation Notes

Oneshot: about 40 changed source lines in one file plus tests; no design branch.

- `crates/maos-bin/src/cassette_replay.rs`: `CassetteRecorder::record` builds the entry and passes it through `read_recorded_plan` (the reader's own check: plan hash, applied bound, reasoning count within billed output) before the push; failure returns a fixed refusal. Both `CassetteRecordPort::complete` and `CassetteRecordProvider::complete` surface it as an error instead of a successful recording. Nothing is appended, so a prior recording, its flush state and replay stay intact.
- `CassetteRecordProvider::check_intent` now refuses continuations, then a plan that cannot be written exactly, then asks the wrapped driver. Guard order prepare -> check_intent -> reserve therefore reaches the driver's refusal for recording. `check_recording` and `complete_recorded` keep the trait default (refuse without calling the driver); replay is unchanged (a replay driver has no transport, and its plan comparison depends on the cursor).
- Tests (`cassette_inconsistent_observation_*` in the unit module): valid counts none/0/less/equal round-trip through writer and reader; reasoning above output and an oversize applied record are refused with a fixed message, file bytes and flush state unchanged, replay serves the one prior entry; port path; intent refusal before the driver with zero driver calls and a shared fingerprint conferring nothing. `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs::a_recording_provider_refuses_the_drivers_intent_before_a_reservation`: budget-spy through the real guard, zero POSTs, zero ledger rows, admission preserved.
- No new variant, no wire change, no committed cassette or golden touched; kernel untouched.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-bin --lib cassette_inconsistent_observation` -- expected: 4 tests pass
- `cargo test --locked --offline -p maos-bin --lib` -- expected: pass
- `cargo test --locked --offline -p maos-bin` -- expected: only the known baseline reds and flakes
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- expected: exit 0

## Review Triage Log

### 2026-12-18 — Review pass
No review subagent tool was available in this run; the quick lens (acceptance criteria, rules, bugs) was executed sequentially by the builder against the diff since the baseline.
- verdicts: 2 findings — high 0, medium 0, low 2, false 0, maybe-false 0
- findings:
  - `[low]` `[patch]` The new budget-spy test used the field-reassignment pattern clippy flags — fixed to struct initialization.
  - `[low]` `[reject]` Replay drivers do not run the plan check in `check_intent` — the plan comparison depends on the replay cursor and a v1 entry compares nothing, so a side-effect-free pre-check would refuse requests replay serves today; the continuation preflight on replay already precedes reservation and is covered by existing guard tests.

## Planted Reds

Count: 2 (one per fix; the valid-count round trip passes before and after by design, the reader owning that half).
- P1 recorder validation: delete the `read_recorded_plan(...)` check in `CassetteRecorder::record`. Red: `cassette_inconsistent_observation_is_refused_without_touching_the_recording` and `..._on_the_port_path_too` (2 failed, 2 passed). Touch-to-red 4 s; restored with `cp` of the saved copy, `cmp` identical; green 3 s.
- P2 wrapper delegation: replace `self.inner.check_intent(req)` with `Ok(())` in `CassetteRecordProvider::check_intent`. Red: `..._recording_refuses_intent_before_the_driver` (unit) and `budgets_24_6::a_recording_provider_refuses_the_drivers_intent_before_a_reservation` (left `[("unknown", 103000, None)]`, right `[]`). Red 3 s unit, 7 s spy; restored by `cp`; green 7 s.

### Planted reds for the round-trip test

Test: `cassette_replay::tests::cassette_inconsistent_observation_round_trips_each_valid_count` (`-p maos-bin --lib cassette_inconsistent_observation_round_trips`). Each mutation was applied to `crates/maos-bin/src/cassette_replay.rs` from a `cp` backup, the test run, then restored by `cp`; `cmp` against the backup identical; the unmutated test green (1 passed) after the last restore. No test change was needed.

| Case | Production mutation | Red (failing assertion) | Restore verified |
|---|---|---|---|
| none | `CassetteRecorder::record` writes `seen.reasoning_tokens.unwrap_or(0)` (absent count recorded as 0) | `assert_eq!(plan.reasoning_tokens, count)` at the `None` iteration (line 1935) | `cmp` identical |
| 0 | `record` drops a zero count (`.filter(\|n\| *n != 0)`) | `assert_eq!(plan.reasoning_tokens, count)` at the `Some(0)` iteration (line 1935) | `cmp` identical |
| less than output | `read_recorded_plan` accepts only 0 or counts at/above output (`*n == 0 \|\| *n >= output_tokens`) | `complete(...).unwrap()` at the `Some(3)` iteration: `cassette record refused: inconsistent observation` (line 1931) | `cmp` identical |
| equal to output | `read_recorded_plan` bound made strict (`*n < output_tokens`) | `complete(...).unwrap()` at the `Some(8)` iteration (`Some(3)` passed first): same refusal (line 1931) | `cmp` identical |

## Auto Run Result

Status: built

- Summary: a recording is refused, never appended, when the reader would not reopen it (reasoning tokens above billed output, applied record over its bound), with the fixed error `cassette record refused: inconsistent observation` on both the port and provider paths; the recording wrapper's `check_intent` now also runs the plan check and the wrapped driver's `check_intent`, so a refusal precedes the budget reservation.
- Files: `crates/maos-bin/src/cassette_replay.rs` (fix and four `cassette_inconsistent_observation_*` tests); `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` (budget-spy test); this plan; the story and `tickets.toml` entry (the spy filter registered in `verify`).
- Review: 2 findings; 1 patch applied, 1 rejected (see log); deferred 0.
- Follow-up review recommendation: false (no high patched, fewer than two medium).
- Verification: `--lib cassette_inconsistent_observation` 4 passed; `--test operator_plane_24 a_recording_provider_refuses` 1 passed; `-p maos-bin --lib` 146 passed; `-p maos-bin` whole suite 2055 passed, 45 failed in 12 test targets, all a subset of the 19 targets that failed in the earlier run at build start and all from missing staged fixtures, a missing cgroup mode variable, or spawned children (including the known `crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`); `check-kernel-baseline` PASSED (29349 lines, pinned 29349); kernel diff since baseline empty.
- Residual risks: the build-start comparison run overlapped a first source edit, so the baseline is the known-red list plus the failure causes above rather than a clean pre-change run.

## Review fix round

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| P2: the budget-spy test accepted any error | the refusal must be `InferenceError::MalformedResponse` with exactly `reasoning intent unsatisfiable: thinking_off_unavailable` | `operator_plane_24 a_recording_provider_refuses_the_drivers_intent_before_a_reservation` | driver refusal text changed -> red (left `reasoning intent refused: ...`); restored by `cp`, `cmp` clean |
| P2: failing targets compared, not tests | left to the whole-suite comparison by test name against a clean baseline worktree, done by the orchestrator | n/a | n/a |

Verification: `operator_plane_24 a_recording_provider_refuses` 1 passed.

## Operator decisions (2026-12-18)

The operator (Myoungki Jung) accepts the replay concurrency limit as a known limit (two identical requests racing for a cassette's last entry can leave the loser a virtual ledger charge; no vendor spend), recorded in the 35.3 plan's `## Review fix round 3`, and accepts every ticket of epic 35 as done.
