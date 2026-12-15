---
title: 'Record requested and returned model identity independently'
type: bugfix
ticket: 1
created: '2026-12-15'
status: done
baseline_revision: 'c01a8c0d95b703a28a6d18c6b978f552fe33d947'
route: full
route_source: auto
risk: high
review: thorough
review_source: pinned
lenses_ran: [identity, serving-boundary, acceptance]
review_loop_iteration: 2
followup_review_recommended: false
context: ['docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** Chat-compatible OpenAI/Kimi, Gemini and Ollama substitute the requested model for the returned model. Ordinary Anthropic extracts it but does not enforce equality. This can hide a substitution and price a call as the wrong model.

**Approach:** Verify wire identity at the drivers. In the serving host, carry one observation scoped to the individual request through the existing synchronous adapter so actual usage is journaled before the host refuses the result. Do not treat replay as a new wire observation.

## Boundaries & Constraints

**Always:** Preserve pins/defaults and request bytes, use exact string equality, account for observed usage once, and fail closed. No kernel changes, baseline repin, gates, dependencies, features, WIT, live provider calls or paid runs.

**Never:** Authenticate old receipts, reprice an unknown model as the request, record a refused answer as a cassette success, or implement 31.2–31.6.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|---|---|---|---|
| Exact | Explicit pin or driver default equals returned id | Answer, paired audit observation and exact token accounting | None |
| Different | Valid but different model id | Paired audit observation and tokens against returned model; no answer | Non-retryable refusal |
| Absent or invalid | Missing, empty, malformed or unsafe model id | Null returned id, exact tokens in cost frame with unknown model; no answer | Non-retryable refusal |
| Replay / recorded | Historical cassette or live receipt path | No new wire evidence on replay; recorded path still binds the exact model and receipt | No receipt on mismatch or missing evidence |

</intent-contract>

## Code Map

- `crates/maos-domain/src/ports/inference.rs` — non-exhaustive request can carry a single per-exchange observation. Keep the host's accounting capture separate from ordinary driver success.
- `crates/maos-providers/src/{provider,anthropic,openai,gemini,ollama}.rs` — exact on wire; `modelVersion` on Gemini; shared strict identity normalization, no request substitution.
- `crates/maos-kernel-core/src/inference/mod.rs:370-496` — read-only; emits CostAttribution only on success, prior to capability recheck. Do not touch.
- `crates/maos-bin/src/{main,workflow,budget_control,cassette_replay}.rs` — common live host wiring, workflow refusal, budget reservation and cassette boundaries.

## Tasks & Acceptance

**Execution:**
- [x] Separate requested and returned identity in all five live provider identities; keep strict recorded completion.
- [x] Wrap production host inference, including bound ports; keep replay/fixtures unobserved, reject mismatch after journal accounting and keep it out of cassette success. Preserve conservative reservation when actual pricing is not authorized.
- [x] Run the four filed targets; witness cost-frame model and exact token dimensions for matching, mismatched and unknown identity, including Gemini thoughts.

**Acceptance Criteria:**
- Given a provider reply with a valid matching identity, when dispatched with a pin or default, then the body and pair identify the actual wire request and reply.
- Given a completed reply with usage but a mismatch or unusable returned identity, when served, then no answer is exposed, an audit event records the pair and observed usage, and the existing cost frame carries the returned identity or unknown exactly once.
- Given a recorded completion or historical replay, when consumed, then receipt checks remain strict and no new vendor observation is invented.

## Implementation Notes

- Decision (2026-12-15, delegated defaults): exact matches only; no aliases or normalization into accepted ids. Missing/invalid identity is unknown, refused, and accounted without inventing a model or using the requested price. Keep an already charged reservation when the price cannot be bound to the response.
- Decision (2026-12-15, delegated defaults): a structured, versioned composition-root Transparency Log telemetry event owns the pair and raw usage for one observation; leave existing single-model cost and inference schemas unchanged. A capability token links the scope, not a claimed unique foreign key to an existing cost row. Recorded receipts remain exact; no historical rewrite.
- Decision (2026-12-15, delegated defaults): no kernel exception. The autonomous instruction authorizes using these defaults and bypassing planning interaction; acceptance status still requires the repository's proof.

## Plan Change Log

The first focused check caught a shared parser loosening Anthropic's existing model-id bound. Preserve its original alphabet and 128-byte limit. Review also found two live paths that the root guard did not cover; wire capture according to the drivers actually selected, including live halt/distill evaluation, without observing replay.

## Review Triage Log

### 2026-12-15 — Independent static review

- `[high]` Credential-bearing request models could reach paired audit; reject credential echoes before transport.
- `[medium]` URI-like returned identities could retain credentials; exclude URI-shaped and userinfo ids.
- `[medium]` Exact usage was lost from the pair after post-call token revocation; carry usage in the scoped observation. Both identity and serving reviews found this.
- `[high]` Legacy implicit replay may retain live router drivers; disable capture only when cassette drivers actually replace the router.
- `[high]` Live halt/distill evaluation used a bare adapter; pass the root's attribution wrapper into that recording path only.
- `[medium]` The receiptless success witness lacked a model; isolate missing receipt from missing model.
- `[medium]` The production workflow fake echoed every requested model; add mismatch and missing-model hard-refusal witnesses.
- `[medium]` The cost test did not exercise subscription to the guarded reservation ledger; add a reservation witness for an unattributable reply.
- `[medium]` The cost test did not speak to cassette authorization; exercise refused record and unchanged replay.

### 2026-12-15 — Boundary recheck

- `[high]` A configured requested id could be URI-shaped and reach the new audit event; the bounded model grammar now applies before dispatch to requested as well as returned ids.
- `[medium]` Credential scanning accepted unbounded candidate inputs; validate length first. For a weak key, detect exact equality rather than treating a single letter in a known model id as a credential echo.
- `[high]` A direct driver can request an accounting-only return; clear answer text on identity refusal before returning it to that caller.
- `[medium]` The pre-existing kernel `InferenceCall` intent may show an explicit caller-supplied pin after a provider refusal. The new paired event and cost attribution do not publish a rejected credential-bearing pin; changing the legacy inference intent is outside this ticket's no-kernel ruling.

## Verification

- `cargo test --locked --offline -p maos-providers --test model_attribution_f1 --test recorded_completion_28_4`
- `cargo test --locked --offline -p maos-bin --test manifest_model_pin_s1 --test model_attribution_cost_f1`
- `cargo run --locked --offline -p xtask -- check-ticket-tree`
- Each intended test must run; check caller regressions, prove the refusal witness fails with the comparison disabled, then restore and rerun.

Planted red (one plant): in `crates/maos-providers/src/provider.rs`, temporarily removed the returned-model equality clause in `finish_live`'s ordinary return path. `model_attribution_f1` ran `substituted_or_unusable_identity_refuses_without_capture_but_keeps_wire_usage_for_accounting` once and failed with `unwrap_err()` on an `Ok` response with returned model `other-model`; Cargo exit 101, one second wall-clock. Restored the comparison in place before the green run.

## Auto Run Result

Status: done

- The drivers observe the real requested and returned model; unknown and substituted models refuse the answer. Serving and live evaluation keep validated usage in the journal; replay and strict receipt semantics are unchanged.
- `maos-domain` carries the per-request observation; `maos-providers` validates wire identities; `maos-bin` journals and refuses after accounting; `maos-bench` connects live evaluators to that boundary without changing replay.
- Three static review lenses and two trust-boundary rechecks. Corrections and the retained legacy kernel-intent limit are in Review Triage Log.
- Final restored tree: focused `maos-providers` tests (115 passed, 3 ignored), `maos-bin` attribution/manifest/workflow/replay/evaluation tests plus the filtered `operator_plane_24` budget witness (94 passed), `git diff --check`, and `xtask check-ticket-tree` passed. No live provider call or spend.
- Landed on `main` at `06e279be2ff5fa2dd903ac3724b0fd3373247d07`. [Hosted discipline, attempt 1](https://github.com/lunarpulse/maos/actions/runs/49486526483/attempts/1) passed at that exact revision: `workspace-test-suite`, `release-ready` and `aggregate` succeeded. Closed under the operator's instruction to accept only after green CI.

## Landing evidence

- Scoped `cargo run --locked --offline -p xtask -- prepush --json` on `e485c88410c288ab561b9b1c2373fc121886c0d4`: exit 1 in 1,361 s; 47 checks passed, 5 skipped, `scoped-nextest` red. No push.
- The new `model_attribution.rs` was missing from the cohort composition-root scanner's inventory. Enrolled it without changing the negative assertion; the corrected test passed.
- Targeted rerun with `umask 022` and truthful `MAOS_17_2_CGROUP_MODE=undelegated`: 26 passed, 1 failed. The exclusive-copy permission fixture and all selected spawned-scope cases pass in that environment; this is not delegated-cgroup proof.
- The remaining failure was the documented `wasm_skill_authoring_20_8::signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`: the installed component declares a CPU/PID cap and cannot start without a writable delegated cgroup. The local cgroup mount is read-only. No prepush pass is claimed.
- Decision (2026-12-15, operator): for 31.1 only, authorize the landing push despite the local cgroup substrate failure. Use the `main` push's hosted `discipline` run as the acceptance gate; do not start a separate branch run or close the ticket before it passes. No standing prepush exception.
- After the operator separated local development from delegated-cgroup proof, the normal scoped `prepush --json` passed: exit 0 in 1,068 s with 48 passing checks and 6 explicit skips. The signed WASM witness is one local skip; scoped nextest passed, and the delegated hosted checks are unchanged. The one-time exception was not needed.
- The closing commit changes only this plan, not source or CI configuration. It uses the landing SHA's hosted evidence and does not start a second full CI run for the status change.
