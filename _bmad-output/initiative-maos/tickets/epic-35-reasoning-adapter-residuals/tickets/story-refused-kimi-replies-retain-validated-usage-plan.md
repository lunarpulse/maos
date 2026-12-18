---
title: 'Refused Kimi replies retain validated usage'
type: bugfix
ticket: '1'
created: '2026-12-18'
status: built
baseline_revision: 'e64da496a96c6bac0985e26ac9c4795c4198f5bd'
route: full
route_source: auto
risk: high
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

**Problem:** A Kimi Chat reply cut off with an explicit `null` message content is refused by the shared Chat parser before usage is read, so a billable exchange leaves no usage with the host.

**Approach:** For the Kimi dialect only, when the refused reply is `finish_reason: length`, `content: null`, names exactly the requested model and carries valid usage (and a valid reasoning breakdown), publish the exchange observation (usage included) into the request's capture slot and still return the typed `Serde` refusal. Reply text is never produced and `reasoning_content` is never read.

## Boundaries & Constraints

**Always:** Refusal stays `ProviderError::Serde` with a fixed message; the observation is published only when every fallible reply metadata check has passed; request-side behavior and all default wire bytes are unchanged; guard order prepare -> check_intent -> reserve holds on every driver path.

**Never:** Treat null content as a valid answer; retain usage for a mismatched/absent returned model, invalid/missing usage, absent content key, non-`length` stop, or non-Kimi identity; change `""` handling (still an accepted answer); touch kernel source, baseline, cassettes, Spirit archives, goldens, dependencies; add error/outcome variants; ticket refs, ids, credentials or reply bytes in comments or diagnostics. Sibling stories 35.3 (Anthropic effort) and 35.6 (Anthropic tool replies) own `anthropic*.rs`.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Billed refusal | Kimi, slot installed, `content:null`, `length`, exact model, valid usage | Observation published once with that usage and matching model; no text returned | `Serde` refusal |
| No slot | same, no capture slot | no publication | `Serde` refusal |
| Bad metadata | usage missing/invalid, model absent/mismatched, bad reasoning breakdown | nothing published | `Serde` refusal |
| Other shapes | content key absent, `stop`/other finish with null, OpenAI identity | nothing published | `Serde` refusal |
| Accepted shapes | `""` with `length`, ordinary Kimi/OpenAI replies | unchanged answers | none |
| Intent refusal | Refuse intent, credential-echo pin, on all four driver paths | zero POSTs, zero reservations through a guard spy | typed refusal |

</intent-contract>

## Code Map

- `crates/maos-providers/src/openai.rs` -- `exchange` (non-continuation branch) and `parse_openai_response`; the only production file changed.
- `crates/maos-providers/src/provider.rs` -- `finish_live` publication pattern, `returned_model`, `redact_model_credential`, `reasoning_breakdown`, `test_support`; reused, unchanged.
- `crates/maos-bin/src/model_attribution.rs` -- host: on `Err` with a published observation it journals the usage frame exactly once; `budget_control.rs::settle` keeps an `Err` charged at its reservation. Unchanged.
- `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` -- real `GuardedProvider` plus ledger harness; gains a Kimi witness.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-providers/src/openai.rs` -- retain refused-null usage under the capture slot; `kimi_refused_usage_*` lib tests incl. counting host and guard-order spy
- [x] `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` -- Kimi null reply through the real budget guard: one POST, charged at reservation

**Acceptance Criteria:**
- Given the AC1-AC4 of the story, when the listed tests run, then each passes and each fails with its fix planted out.

## Implementation Notes

- Route full by the line estimate; the harness has no subagent tool, so the plan was implemented and reviewed in the main session.
- `openai.rs`: on a parse refusal under the Kimi dialect, `retain_refused_usage` publishes the exchange observation (exact model receipt, validated usage, validated reasoning breakdown, recorded applied params) only for `content: null` with `finish_reason: length` and an installed empty capture slot. The refusal stays `ProviderError::Serde`; success paths, wire bodies and the tool-turn path (which already keeps usage on refusals) are unchanged.
- Host accounting: `ModelAttributionPort` journals the observation usage once on `Err` with a published observation; `GuardedProvider` settles an `Err` whose observation matches the priced model at that validated usage; a mismatched receipt stays charged at its reservation.
- No variant added, so no consumer arms. Kernel source untouched. `tests/fixtures`, cassettes and archives untouched; round-trip golden tests green.
- Guard order audited on `complete`, `check_intent`, `check_recording`, `complete_recorded` of the Kimi and OpenAI drivers: zero POSTs and zero reservations for sampling, thinking-off, effort and credential-echo refusals. The fixture replay provider and replay ports have no transport; their preflight is unchanged and pinned by `a_continuation_is_refused_at_preflight_so_a_guard_reserves_nothing`.
- Tests: six `kimi_refused_usage_*` lib tests; one maos-bin witness through the real budget guard and ledger.
- Planted reds (restored with `cp` from a clean copy, `cmp` confirmed; 9 plants, about 10 s each incremental): remove the retain call -> accounted-once and breakdown tests red; drop the model-receipt check -> not-published matrix red; drop the null/length shape check -> matrix red; reserve before `check_intent` in the spy -> intent-refusal test red; drop the Kimi-dialect gate -> other-identity test red; refuse `""` content -> accepted-shapes test red; drop breakdown validation -> breakdown and matrix red; remove the retain call -> maos-bin witness red.

## Plan Change Log

## Review Triage Log

### 2026-12-18 — Review pass
- verdicts: 3 findings — high 0, medium 0, low 3, false 0, maybe-false 0
- findings:
  - `[low]` `[reject]` `retain_refused_usage` hardcodes the `kimi` provider id — it is only reachable under `Dialect::Kimi`, which `resolve` yields only for the `kimi` identity; passing it would add a parameter with no caller that differs.
  - `[low]` `[reject]` Credential collision control is a pin echoing the credential, not a rate-bucket fingerprint collision — the fingerprint collision concerns continuation isolation (pinned elsewhere); the pre-transport refusal path here keys on the model echo check.
  - `[low]` `[reject]` Replay providers are not exercised with counting transports — they have no transport; their preflight is unchanged and already pinned by existing tests.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-providers --lib kimi_refused_usage` -- expected: >=1 test, pass
- `cargo test --locked --offline -p maos-providers --lib` / `-p maos-providers` -- pass
- `cargo test --locked --offline -p maos-bin --test operator_plane_24 kimi_refused_usage` -- >=1 test, pass (rebuild bins first)
- `cargo test --locked --offline -p maos-bin` -- whole suite; failing test names are compared in the failing-test-name baseline comparison in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- exit 0

## Auto Run Result

Status: built

- Summary: a Kimi Chat reply cut off with `content: null`, exact model receipt and valid usage is still refused (`ProviderError::Serde`), and its validated usage is published to the host's capture slot so it is journaled once; reservation semantics are unchanged.
- Files: `crates/maos-providers/src/openai.rs` (retain call, helper, six `kimi_refused_usage_*` tests), `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` (real budget guard witness), the story's Verification, the entry's `verify`, this plan.
- Review: one quick lens, run sequentially in the main session (no subagent tool); 3 low findings, all rejected with reasons above; 0 patched, 0 deferred.
- Follow-up review recommended: false (nothing patched).
- Verification: `-p maos-providers --lib kimi_refused_usage` 6 passed; `--lib` 77 passed, 3 ignored; whole `-p maos-providers` all binaries green; `-p maos-bin --test operator_plane_24 kimi_refused_usage` 1 passed; whole `-p maos-bin` is compared by failing test name in the failing-test-name baseline comparison in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`; `check-kernel-baseline` PASSED (29349 lines, 89 files); clippy on openai.rs clean.
- Residual risks: contentless (absent or null) content on `length` is not claimed as vendor behavior.

## Review fix round

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| High: a validated refused reply stays charged at the full reservation | `GuardedProvider` settles an error result at the usage of the observation published for this attempt when it matches the priced model (`BudgetControl::settle_usage`); a mismatched receipt keeps the reservation; no new error variant, kernel untouched | `operator_plane_24 kimi_refused_usage_is_visible_to_the_host_and_settles_at_its_actual_cost`: matching reply settles at 10,100, mismatched stays 119,200 | settlement arm removed -> red (`charged amount`: 119200 vs 10100) |
| High: `length` reply with `content` omitted loses usage | usage retained for a `message` object with `content` absent or null; non-null content and a non-object message stay plain refusals | `kimi_refused_usage_is_retained_for_an_absent_or_null_content_on_both_paths` (`complete` and `complete_recorded`); matrix gains non-object and absent message | require explicit null again -> red (`complete retains the usage`) |
| Medium: ordering proof lived in a test double | double removed; production-guard test with a known, priced pin equal to the credential: typed `ModelPinRefused`, no attempt row, zero POSTs, then a sendable control; forced fingerprint-collision test now runs behind the production guard and asserts zero spend then a reserved control | `operator_plane_24 kimi_refused_usage_a_pin_equal_to_the_credential_is_refused_before_a_reservation`; `continuation_isolation_s8 forced_fingerprint_collision` | reserve before `check_intent` in `GuardedProvider` -> both red (spend 2,307,200 vs 0) |

Verification: `-p maos-providers` whole 92 lib passed (3 ignored) and every integration binary green; `operator_plane_24 kimi_refused_usage` 2 passed; `continuation_isolation_s8 forced_fingerprint_collision` 1 passed; `check-kernel-baseline` PASSED (29349). Whole `-p maos-bin` is compared by test name by the orchestrator.

## Review fix round 2

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| High: the guard's error settlement trusted a receipt-vs-receipt match on a slot shared with the caller | each metered dispatch with a slot gets a private slot; a refused reply settles at validated usage only when the observation's requested and returned model equal the PRICED pin, otherwise at the reservation; the caller's slot is filled afterwards; a request with no slot is dispatched unchanged | `operator_plane_24 kimi_refused_usage_each_dispatch_settles_on_its_own_observation`: first reply settles at 10,100, a second reply that publishes nothing on the same slot stays at 119,200, a slotless request stays at 119,200 with no observation; the exact-model (10,100) and mismatched (119,200) cases of `kimi_refused_usage_is_visible_to_the_host_and_settles_at_its_actual_cost` still hold | settlement reads the shared request slot again -> red |
| Medium: baseline compared by target | pointer to the failing-test-name baseline comparison in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md` | n/a | n/a |

No new filter: the new test is selected by the registered `kimi_refused_usage` filter (3 `operator_plane_24` tests). Verification: `-p maos-bin --test operator_plane_24 kimi_refused_usage` 3 passed; `continuation_isolation_s8 forced_fingerprint_collision` 1 passed; `-p maos-providers` whole green.

## Review fix round 3

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| P2: the guard decided "slot installed" from two reads of the shared slot, so a concurrent fill could skip the private slot | additive `InferenceRequest::has_model_observation_slot` reads the installed `Option` once, independent of the lock contents; the guard installs the private slot on it | `operator_plane_24 kimi_refused_usage_an_installed_observation_slot_is_detected_whatever_it_holds` (absent, empty, filled) | predicate narrowed to "installed and empty" -> red (1 failed) |

The race itself is not reproducible deterministically; the test pins the predicate's contract. No new filter: the test is selected by the registered `kimi_refused_usage` filter (4 `operator_plane_24` tests). Verification: `operator_plane_24` whole 122 passed; `-p maos-providers` whole green; `check-kernel-baseline` PASSED (29349). Whole-binary baseline comparison: `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.

## Operator decisions (2026-12-18)

The operator (Myoungki Jung) ratifies the implemented behaviour for a refused Kimi reply whose assistant message omits `content` or carries it as null: validated usage is retained for accounting and the refusal text is unchanged. This supersedes the intent contract's statement that an absent key retains nothing.
